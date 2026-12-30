//! QuickJS-NGで [`JsEngine`] を実装する。OSに依存しないので、headless、Android、Linux、
//! Windowsで使える。

use std::io;
use std::thread::{Builder, JoinHandle};

use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Function, Object, Runtime};
use ruvo_platform::{JsEngine, ScriptError};

/// 1つのアプリを動かすJSの実行環境。
pub struct QuickJsEngine {
	runtime: Runtime,
	context: Context,
}

/// アプリが使えるスタックの大きさ。`View` を 1000 段重ねても足りる大きさにする。
/// 呼び出すスレッドのスタックはこれより広くする(Windows は各ホストの build.rs で広げる)。
const STACK_SIZE: usize = 4 * 1024 * 1024;

impl QuickJsEngine {
	/// 空の実行環境を作る。
	pub fn new() -> Result<Self, ScriptError> {
		let runtime = Runtime::new().map_err(|error| failure(&error))?;

		runtime.set_max_stack_size(STACK_SIZE);
		let context = Context::full(&runtime).map_err(|error| failure(&error))?;

		Ok(Self { runtime, context })
	}

	/// 待っているPromiseの処理をすべて進める。
	fn drain_jobs(&self) {
		// 処理の中の例外は、JS側の土台が記録するか、Promiseの拒否になる。失敗した処理は
		// 取り除かれているので、残りを続ける。
		while self.runtime.is_job_pending() {
			let _ = self.context.with(|ctx| ctx.drain_jobs());
		}
	}
}

/// 作ったスレッドから、使うスレッドへ丸ごと渡す実行環境。
pub struct PreparedEngine(QuickJsEngine);

// SAFETY: runtime と context、それらが共有する参照カウントは、すべてこの値の中にだけある。複製を外へ
// 渡さないので、値を移した後に元のスレッドから触れるものは残らない。QuickJS はスレッド固有の変数を
// 使わず、スタックの上端は `Context::with` が呼び出しのたびに今のスレッドのものへ直す。
unsafe impl Send for PreparedEngine {}

impl PreparedEngine {
	/// 受け取ったスレッドで使い始める。
	pub fn into_engine(self) -> QuickJsEngine {
		self.0
	}
}

/// 別のスレッドで実行環境を作り、スクリプトを評価しておく。アプリの起動を待たせないために使う。
pub fn prepare(
	name: &'static str,
	source: String,
) -> io::Result<JoinHandle<Result<PreparedEngine, ScriptError>>> {
	Builder::new()
		.name("ruvo-js".to_owned())
		// JS が使い切っても Rust と C の呼び出しが収まるよう、上限の倍を取る。
		.stack_size(STACK_SIZE * 2)
		.spawn(move || {
			let mut engine = QuickJsEngine::new()?;

			engine.eval(name, &source)?;
			Ok(PreparedEngine(engine))
		})
}

impl JsEngine for QuickJsEngine {
	/// スクリプトを評価する。
	fn eval(&mut self, name: &str, source: &str) -> Result<(), ScriptError> {
		let result = self.context.with(|ctx| {
			let mut options = EvalOptions::default();

			options.strict = false;
			options.filename = Some(name.to_owned());
			ctx.eval_with_options::<(), _>(source, options)
				.catch(&ctx)
				.map_err(|error| script_error(name, &error))
		});

		self.drain_jobs();
		result
	}

	/// `__ruvoHost` の関数を呼ぶ。
	fn call(&mut self, function: &str, argument: &str) -> Result<String, ScriptError> {
		let result = self.context.with(|ctx| {
			call_host(&ctx, function, argument)
				.catch(&ctx)
				.map_err(|error| script_error("ruvo:bootstrap", &error))
		});

		self.drain_jobs();
		result
	}

	/// 循環参照を集める。
	fn collect_garbage(&mut self) {
		self.runtime.run_gc();
	}
}

/// 土台の関数を探して呼ぶ。
fn call_host(ctx: &Ctx<'_>, function: &str, argument: &str) -> rquickjs::Result<String> {
	let host: Object = ctx.globals().get("__ruvoHost")?;
	let function: Function = host.get(function)?;

	function.call((argument,))
}

/// JSの外で起きた失敗をエラーにする。
fn failure(error: &rquickjs::Error) -> ScriptError {
	ScriptError {
		message: error.to_string(),
		..ScriptError::default()
	}
}

/// 例外の説明と、`name` の中の位置を取り出す。
fn script_error(name: &str, error: &CaughtError<'_>) -> ScriptError {
	let CaughtError::Exception(exception) = error else {
		return ScriptError {
			message: error.to_string(),
			module: Some(name.to_owned()),
			..ScriptError::default()
		};
	};
	let kind: String = exception.get("name").unwrap_or_else(|_| "Error".into());
	let message = exception.message().unwrap_or_default();
	let stack = exception.stack().unwrap_or_default();
	let position = stack.lines().find_map(|line| position_in(line, name));

	ScriptError {
		message: format!("{kind}: {message}"),
		module: Some(name.to_owned()),
		line: position.map(|(line, _)| line),
		column: position.map(|(_, column)| column),
		..ScriptError::default()
	}
}

/// `at 関数 (ファイル:行:列)` の形の1行から、行と列を読む。
fn position_in(frame: &str, name: &str) -> Option<(u32, u32)> {
	let start = frame.find(&format!("{name}:"))? + name.len() + 1;
	let mut numbers = frame[start..].trim_end_matches(')').split(':');
	let line = numbers.next()?.parse().ok()?;
	let column = numbers.next().and_then(|text| text.parse().ok());

	Some((line, column.unwrap_or(1)))
}
