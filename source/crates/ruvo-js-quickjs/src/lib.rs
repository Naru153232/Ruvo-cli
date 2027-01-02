//! QuickJS-NGで [`JsEngine`] を実装する。OSに依存しないので、headless、Android、Linux、
//! Windowsで使える。

mod limits;

use std::io;
use std::thread::{Builder, JoinHandle};

use rquickjs::context::EvalOptions;
use rquickjs::function::This;
use rquickjs::{
	CatchResultExt, CaughtError, Context, Ctx, Exception, Function, Object, Runtime, Value, qjs,
};
use ruvo_platform::{JsEngine, ScriptError, msg};

pub use limits::Limits;

/// 1つのアプリを動かすJSの実行環境。
pub struct QuickJsEngine {
	limits: Limits,
	/// 強制終了では JS の finally も飛ばされる。残ったジョブも含めて環境ごと手放す。
	vm: Option<Vm>,
}

/// Context が Runtime を所有する。実行中の時計はこの環境だけで共有する。
struct Vm {
	context: Context,
	timer: limits::Timer,
}

/// アプリが使えるスタックの大きさ。`View` を 1000 段重ねても足りる大きさにする。
/// 呼び出すスレッドのスタックはこれより広くする(Windows は各ホストの build.rs で広げる)。
const STACK_SIZE: usize = 4 * 1024 * 1024;

impl Vm {
	/// 最初のコンテキストを作る前に、起動時にも使う上限を決める。
	fn new(limits: Limits) -> Result<Self, ScriptError> {
		let runtime = Runtime::new().map_err(|error| failure(&error))?;

		runtime.set_max_stack_size(STACK_SIZE);
		let timer = limits.install(&runtime);
		let context = Context::full(&runtime).map_err(|error| failure(&error))?;

		Ok(Self { context, timer })
	}
}

impl QuickJsEngine {
	/// 開発用の既定値で空の実行環境を作る。
	pub fn new() -> Result<Self, ScriptError> {
		Self::with_limits(Limits::development())
	}

	/// ホストが指定した上限で始める。更新で作り直すときにも同じ値を使う。
	pub fn with_limits(limits: Limits) -> Result<Self, ScriptError> {
		Ok(Self {
			limits,
			vm: Some(Vm::new(limits)?),
		})
	}

	/// 評価と呼び出しのどちらでも、同期処理と続きのジョブを一緒に時間内に収める。
	fn run<T>(
		&mut self,
		name: &str,
		work: impl FnOnce(&Ctx<'_>) -> rquickjs::Result<T>,
	) -> Result<T, ScriptError> {
		let Some(vm) = &self.vm else {
			return Err(diagnostic(name, msg!("js.stopped")));
		};

		vm.timer.begin();
		let result = vm.context.with(|ctx| {
			let result = work(&ctx)
				.catch(&ctx)
				.map_err(|error| script_error(name, &error));

			if matches!(result, Err(Fault::Stopped(_))) {
				return result;
			}

			drain_jobs(&ctx, &vm.timer)?;
			result
		});

		match result {
			Ok(value) => Ok(value),
			Err(Fault::Script(error)) => Err(error),
			Err(Fault::Stopped(message)) => {
				self.vm = None;
				Err(diagnostic(name, message))
			}
		}
	}
}

/// 短い Promise が次々に登録されても、ジョブの間で期限を確かめる。
fn drain_jobs(ctx: &Ctx<'_>, timer: &limits::Timer) -> Result<(), Fault> {
	// SAFETY: Context::with の間だけ、今のスレッドが唯一のコンテキストと実行環境を占有する。
	// 返された実行環境は Context が所有し、この関数の外へは渡さない。
	let runtime = unsafe { qjs::JS_GetRuntime(ctx.as_raw().as_ptr()) };

	loop {
		let mut owner = std::ptr::null_mut();
		// SAFETY: 上記の占有中に 1 件だけ進める。owner は呼び出し中だけ書き込めるローカル変数で、
		// 返るのは同じコンテキストへの借用。所有権は移らず、例外はその場で取り出す。
		let status = unsafe { qjs::JS_ExecutePendingJob(runtime, &mut owner) };

		if status == 0 {
			return Ok(());
		}

		if status < 0 {
			let error = CaughtError::from_error(ctx, rquickjs::Error::Exception);

			// 通常の失敗はこれまで通り JS 側で扱う。上限の超過だけはホストへ返す。
			if let Some(message) = stopped(&error) {
				return Err(Fault::Stopped(message));
			}
		}

		if timer.expired() {
			return Err(Fault::Stopped(msg!("js.timeout")));
		}
	}
}

/// 作ったスレッドから、使うスレッドへ丸ごと渡す実行環境。
pub struct PreparedEngine(QuickJsEngine);

// SAFETY: runtime と context、それらが共有する参照カウントは、すべてこの値の中にだけある。複製を外へ
// 渡さないので、値を移した後に元のスレッドから触れるものは残らない。QuickJS はスレッド固有の変数を
// 使わず、スタックの上端は `Context::with` が呼び出しのたびに今のスレッドのものへ直す。
// 割り込みが捕捉するのは Send な時計の共有先と制限時間だけで、スレッドへの参照を含まない。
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
	prepare_with_limits(name, source, Limits::packaged())
}

/// 配布先の端末に合わせて、別スレッドでの評価と受け取り後に同じ上限を使う。
pub fn prepare_with_limits(
	name: &'static str,
	source: String,
	limits: Limits,
) -> io::Result<JoinHandle<Result<PreparedEngine, ScriptError>>> {
	Builder::new()
		.name("ruvo-js".to_owned())
		// JS が使い切っても Rust と C の呼び出しが収まるよう、上限の倍を取る。
		.stack_size(STACK_SIZE * 2)
		.spawn(move || {
			let mut engine = QuickJsEngine::with_limits(limits)?;

			engine.eval(name, &source)?;
			Ok(PreparedEngine(engine))
		})
}

impl JsEngine for QuickJsEngine {
	/// スクリプトを評価する。
	fn eval(&mut self, name: &str, source: &str) -> Result<(), ScriptError> {
		if self.vm.is_none() {
			self.vm = Some(Vm::new(self.limits)?);
		}

		self.run(name, |ctx| {
			let mut options = EvalOptions::default();

			options.strict = false;
			options.filename = Some(name.to_owned());
			ctx.eval_with_options::<(), _>(source, options)
		})
	}

	/// `__ruvoHost` の関数を呼ぶ。
	fn call(&mut self, function: &str, argument: &str) -> Result<String, ScriptError> {
		self.run("ruvo:bootstrap", |ctx| call_host(ctx, function, argument))
	}

	/// 上限を超えた場合、次の更新で土台から評価し直す必要がある。
	fn needs_restart(&self) -> bool {
		self.vm.is_none()
	}

	/// 循環参照を集める。
	fn collect_garbage(&mut self) {
		if let Some(vm) = &self.vm {
			vm.context.runtime().run_gc();
		}
	}
}

/// メソッドとして呼ぶ。文字列以外を暗黙に文字列へ変換しない。
fn call_host(ctx: &Ctx<'_>, function: &str, argument: &str) -> rquickjs::Result<String> {
	let host: Object = ctx.globals().get("__ruvoHost")?;
	let function: Function = host.get(function)?;
	let value: Value = function.call((This(host), argument))?;

	match value.as_string() {
		Some(text) => text.to_string(),
		None => Ok(String::new()),
	}
}

/// JSの外で起きた失敗をエラーにする。
fn failure(error: &rquickjs::Error) -> ScriptError {
	ScriptError {
		message: match error {
			rquickjs::Error::Allocation => msg!("js.memory_limit").to_owned(),
			_ => error.to_string(),
		},
		..ScriptError::default()
	}
}

/// 通常の例外の後は同じ環境で続ける。強制終了の後は評価前の状態に戻す。
enum Fault {
	Script(ScriptError),
	Stopped(&'static str),
}

/// 上限に達した場合は JS で文やスタックを組み立てず、ホスト側で説明を用意する。
fn diagnostic(name: &str, message: &str) -> ScriptError {
	ScriptError {
		message: message.to_owned(),
		module: Some(name.to_owned()),
		..ScriptError::default()
	}
}

/// QuickJS-NG は内部エラーのオブジェクトも作れなければ null を投げる。
/// アプリ自身の throw null と区別できないため、その場合も安全のために環境を捨てる。
fn stopped(error: &CaughtError<'_>) -> Option<&'static str> {
	match error {
		CaughtError::Error(rquickjs::Error::Allocation) => Some(msg!("js.memory_limit")),
		CaughtError::Value(value) if value.is_null() => Some(msg!("js.null_exception")),
		CaughtError::Exception(error) if error.as_value().is_uncatchable_error() => {
			match error.message().as_deref() {
				Some("interrupted") => Some(msg!("js.timeout")),
				None | Some("" | "out of memory" | "out of memory in regexp execution") => {
					Some(msg!("js.memory_limit"))
				}
				_ => Some(msg!("js.stopped")),
			}
		}
		// 確保の失敗がアプリまで捕捉できる例外として届いた場合も、不足した環境では続けない。
		CaughtError::Exception(error) if is_out_of_memory(error) => {
			Some(msg!("js.memory_limit"))
		}
		_ => None,
	}
}

/// QuickJS が確保に失敗したときの例外か。文の大きさなど、ほかの内部エラーは含めない。
fn is_out_of_memory(error: &Exception<'_>) -> bool {
	matches!(
		error.message().as_deref(),
		Some("out of memory" | "out of memory in regexp execution")
	) && (error.get::<_, String>("name")).is_ok_and(|name| name == "InternalError")
}

/// 例外の説明と、`name` の中の位置を取り出す。
fn script_error(name: &str, error: &CaughtError<'_>) -> Fault {
	if let Some(message) = stopped(error) {
		return Fault::Stopped(message);
	}

	let CaughtError::Exception(exception) = error else {
		return Fault::Script(diagnostic(name, &error.to_string()));
	};
	let kind: String = exception.get("name").unwrap_or_else(|_| "Error".into());
	let message = exception.message().unwrap_or_default();
	let stack = exception.stack().unwrap_or_default();
	let position = stack.lines().find_map(|line| position_in(line, name));

	Fault::Script(ScriptError {
		message: format!("{kind}: {message}"),
		module: Some(name.to_owned()),
		line: position.map(|(line, _)| line),
		column: position.map(|(_, column)| column),
		..ScriptError::default()
	})
}

/// `at 関数 (ファイル:行:列)` の形の1行から、行と列を読む。
fn position_in(frame: &str, name: &str) -> Option<(u32, u32)> {
	let start = frame.find(&format!("{name}:"))? + name.len() + 1;
	let mut numbers = frame[start..].trim_end_matches(')').split(':');
	let line = numbers.next()?.parse().ok()?;
	let column = numbers.next().and_then(|text| text.parse().ok());

	Some((line, column.unwrap_or(1)))
}
