//! アプリのJSの読み込みと呼び出し。

use std::collections::{HashMap, HashSet};

use ruvo_platform::{JsEngine, NodeId, ScriptError, Time, message};
use ruvo_protocol::{Module, StackFrame};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::sourcemap::original_position;

/// モジュールの1行目の前に付ける文字列。行番号がずれないように改行を入れない。
const PREFIX: &str = concat!(
	"(({setTimeout,setInterval,clearTimeout,clearInterval,requestAnimationFrame,cancelAnimationFrame})=>",
	"function(__import,__export,__exportStar,__importAsync){\"use strict\";"
);

/// JSがためた結果。
#[derive(Debug, Default, Deserialize)]
pub struct Output {
	/// 画面の変更。1つ目が命令の名前。
	pub ops: Vec<Vec<Value>>,
	/// 最初の分に含まれない操作の件数。
	#[serde(default)]
	remaining: usize,
	pub logs: Vec<(String, String)>,
	/// ブラウザの開発者ツールのように、記録をJSの側で表示し終えているか。
	#[serde(rename = "isShown")]
	pub is_shown: bool,
	errors: Vec<Failure>,
	/// 次のタイマーの時刻。
	pub wake: Option<Time>,
	/// 次に描く前に呼ぶ処理があるか。
	pub frame: bool,
}

/// 空のツリーに必要なノード数の下限。SDK が昇順に作る番号を数え、大きな表の再確保を避ける。
/// 番号自体を容量に使わず、重複や削除で過大にならない範囲だけを数える。
pub(super) fn initial_nodes(ops: &[Vec<Value>]) -> usize {
	let mut last = 0;
	let mut count = 0;

	for op in ops {
		match op.first().and_then(Value::as_str) {
			Some("remove") => break,
			Some("create" | "text") if op.get(2).is_some_and(Value::is_string) => {
				if let Some(id) = op[1].as_u64().filter(|id| *id > last) {
					last = id;
					count += 1;
				}
			}
			_ => {}
		}
	}

	count
}

/// JSで起きた例外。
#[derive(Debug, Deserialize)]
struct Failure {
	message: String,
	module: Option<String>,
	line: Option<u32>,
	column: Option<u32>,
	stack: Vec<StackFrame>,
}

/// 読み込んだモジュールを管理する。
#[derive(Default)]
pub struct Scripts {
	current: HashMap<String, Module>,
	/// 構文の誤りで読み込めず、次の更新でもう一度試すもの。
	failed: Vec<Module>,
	/// 構文の誤りで JS にまだ渡せていない削除。次の差分で復活した ID は除く。
	deferred_removals: HashSet<String>,
}

/// 共通の土台を評価する。
pub fn start(js: &mut impl JsEngine) -> Result<(), ScriptError> {
	let runtime = concat!(
		"(() => {\n",
		include_str!("bootstrap.js"),
		include_str!("scope.js"),
		include_str!("development.js"),
		"installRuvoRuntime(developmentModules);\n})();"
	);

	js.eval("ruvo:bootstrap", runtime)?;
	prepare(js)
}

/// 土台を評価した後に、端末から渡す値を送る。配布版の起動でも呼ぶ。
pub(crate) fn prepare(js: &mut impl JsEngine) -> Result<(), ScriptError> {
	send_entropy(js)?;
	send_messages(js)
}

/// 乱数の元を OS から渡す。得られない環境では、乱数を使う処理だけが失敗する。
#[cfg(not(target_arch = "wasm32"))]
fn send_entropy(js: &mut impl JsEngine) -> Result<(), ScriptError> {
	let mut bytes = [0_u8; 32];

	if getrandom::fill(&mut bytes).is_err() {
		return Ok(());
	}

	let words: Vec<u32> = bytes
		.as_chunks()
		.0
		.iter()
		.map(|part| u32::from_le_bytes(*part))
		.collect();

	js.call("entropy", &json!(words).to_string()).map(drop)
}

/// ブラウザでは、部品がブラウザ自身の `crypto` を使う。
#[cfg(target_arch = "wasm32")]
fn send_entropy(_js: &mut impl JsEngine) -> Result<(), ScriptError> {
	Ok(())
}

/// 共通の JS が出す文を、端末の言語で渡す。
fn send_messages(js: &mut impl JsEngine) -> Result<(), ScriptError> {
	let messages: serde_json::Map<String, Value> = message::MESSAGES
		.iter()
		.filter(|entry| entry.0.starts_with("js."))
		.map(|entry| (entry.0.to_owned(), message::text(entry.0).into()))
		.collect();

	js.call("messages", &Value::Object(messages).to_string())
		.map(drop)
}

/// 土台の関数を呼ぶ。土台は例外を外へ出さないので、失敗はJSエンジン自体の問題を表す。
fn call(js: &mut impl JsEngine, function: &str, argument: &Value) -> Result<String, ScriptError> {
	js.call(function, &argument.to_string())
}

/// イベントに対するアプリの反応。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Response {
	/// 受け取るハンドラーがなかった。
	Ignored,
	/// 長押しかメニューのハンドラーが動いた。続くクリックは止めるが、既定の動作は止めない。
	Heard,
	/// アプリが既定の動作を止めた。
	Prevented,
}

/// イベントを渡し、アプリの反応を返す。
pub fn dispatch(
	js: &mut impl JsEngine,
	now: Time,
	id: NodeId,
	kind: &str,
	payload: &Value,
) -> Result<Response, ScriptError> {
	if js.needs_restart() {
		return Ok(Response::Ignored);
	}

	let event = json!({ "now": now, "id": id, "type": kind, "payload": payload });

	Ok(match call(js, "event", &event)?.as_str() {
		"true" => Response::Prevented,
		"heard" => Response::Heard,
		_ => Response::Ignored,
	})
}

/// 時刻を渡して、タイマー(`tick`)か描画前の処理(`frame`)を動かす。
pub fn advance(js: &mut impl JsEngine, function: &str, now: Time) -> Result<(), ScriptError> {
	call(js, function, &json!(now)).map(drop)
}

impl Scripts {
	/// 次に評価するモジュールを集める。土台の再起動中に失敗しても今回の差分を残す。
	pub fn stage(
		&mut self,
		modules: Vec<Module>,
		removed: Vec<String>,
		full: bool,
		restart: bool,
	) {
		let mut removed: HashSet<String> = removed.into_iter().collect();
		let mut waiting = std::mem::take(&mut self.failed);

		if restart {
			// 破棄した環境には未変更の定義も残っていない。評価待ちの新しい版を優先する。
			for module in &waiting {
				self.current.remove(&module.id);
			}

			waiting.extend(std::mem::take(&mut self.current).into_values());
		}

		if full {
			// 切断中の削除は差分の一覧に載らない。現行のモジュールを基準に再計算する。
			let present: HashSet<_> = modules.iter().map(|module| &module.id).collect();

			removed.extend(
				self.current
					.keys()
					.filter(|id| !present.contains(id))
					.cloned(),
			);
			waiting.clear();
			self.deferred_removals.clear();
		} else {
			let replaced = |id: &str| modules.iter().any(|new| new.id == id);

			removed.extend(self.deferred_removals.drain().filter(|id| !replaced(id)));
			waiting.retain(|old| !removed.contains(&old.id) && !replaced(&old.id));
		}

		waiting.extend(modules);
		self.failed = waiting;
		self.deferred_removals = removed;
	}

	/// モジュールを反映する。すべて評価できたら `true` を返す。失敗したものは次の更新まで残す。
	pub fn apply(
		&mut self,
		js: &mut impl JsEngine,
		entry: &str,
		reset_state: bool,
	) -> Result<bool, ScriptError> {
		let removed = std::mem::take(&mut self.deferred_removals);
		let mut waiting = std::mem::take(&mut self.failed).into_iter();
		let mut first_error = None;
		let mut changed = false;

		while let Some(module) = waiting.next() {
			// 同じコードなら評価し直さない。再接続で全件が届いても状態が残る。
			if self
				.current
				.get(&module.id)
				.is_some_and(|old| old.code == module.code)
			{
				continue;
			}

			let name = serde_json::to_string(&module.id).expect("文字列は必ずJSONにできる");
			let source = format!(
				"globalThis.__ruvoHost.define({name},{PREFIX}{}\n}}));",
				module.code
			);
			let shift = source.find(PREFIX).unwrap_or(0) + PREFIX.len();

			match js.eval(&module.id, &source) {
				Ok(()) => {
					changed = true;
					self.current.insert(module.id.clone(), module);
				}
				Err(mut error) => {
					error.module = Some(module.id.clone());

					if let Some(line) = error.line {
						let map = module.map.as_deref();
						let place = restore((line, error.column), shift as u32, map);

						(error.line, error.column) = (Some(place.0), place.1);
					}

					self.failed.push(module);

					if js.needs_restart() {
						// 次の eval は空の環境を作る。土台を入れ直すまで後続の評価も保留する。
						self.failed.extend(waiting);
						self.deferred_removals = removed;
						return Err(error);
					}

					first_error.get_or_insert(error);
				}
			}
		}

		if let Some(error) = first_error {
			self.deferred_removals = removed;
			return Err(error);
		}

		let before = self.current.len();

		self.current.retain(|id, _| !removed.contains(id));
		let known = self.current.len() != before;

		if !reset_state && !changed && !known && !self.has_pending_retry(js, entry)? {
			return Ok(true);
		}

		let argument = json!({ "entry": entry, "removed": removed, "reset": reset_state });

		Ok(call(js, "apply", &argument)? == "true")
	}

	/// 前の更新で評価に失敗し、変更がなくても評価し直す必要があるかを返す。
	fn has_pending_retry(&self, js: &mut impl JsEngine, entry: &str) -> Result<bool, ScriptError> {
		Ok(call(js, "isStale", &json!(entry))? == "true")
	}

	/// JSがためた結果を受け取る。
	pub fn drain(&self, js: &mut impl JsEngine) -> Result<(Output, Vec<ScriptError>), ScriptError> {
		let text = js.call("drain", "batch")?;
		let invalid = |error: serde_json::Error| ScriptError {
			message: format!("Cannot read the JS result: {error}"),
			..ScriptError::default()
		};
		let mut output: Output = serde_json::from_str(&text).map_err(invalid)?;
		drop(text);

		// 途中で失敗してもツリーの一部だけを更新しないよう、全件を確認してから返す。
		let batch = output.ops.len();

		while output.remaining > 0 {
			let chunk = js.call("drainOps", "")?;
			let ops: Vec<Vec<Value>> = serde_json::from_str(&chunk).map_err(invalid)?;

			if ops.is_empty() || ops.len() != output.remaining.min(batch) {
				return Err(ScriptError {
					message: "Unexpected number of pending operations".into(),
					..ScriptError::default()
				});
			}

			output.remaining -= ops.len();
			output.ops.extend(ops);
		}

		let errors = std::mem::take(&mut output.errors);
		let errors = errors.into_iter().map(|failure| self.resolve(failure));
		let errors = errors.collect();

		Ok((output, errors))
	}

	/// 例外と呼び出しの位置を、元のソースの位置にする。
	fn resolve(&self, failure: Failure) -> ScriptError {
		let mut error = ScriptError {
			message: failure.message,
			module: failure.module,
			line: failure.line,
			column: failure.column,
			stack: failure.stack,
		};

		if let (Some(module), Some(line)) = (&error.module, error.line) {
			let place = self.source_place(module, (line, error.column));

			(error.line, error.column) = (Some(place.0), place.1);
		}

		for frame in &mut error.stack {
			let place = self.source_place(&frame.module, (frame.line, frame.column));

			(frame.line, frame.column) = place;
		}

		error
	}

	/// 評価したコードの中の行と列を、元のソースの行と列にする。
	fn source_place(&self, id: &str, place: Place) -> Place {
		let Some(module) = self.current.get(id) else {
			return place;
		};
		let name = serde_json::to_string(id).expect("文字列は必ずJSONにできる");
		let shift = "globalThis.__ruvoHost.define(,".len() + name.len() + PREFIX.len();

		restore(place, shift as u32, module.map.as_deref())
	}
}

/// 行と、分かっていれば列。1から数える。
type Place = (u32, Option<u32>);

/// 1行目の前に付けた文字列の長さを引き、ソースマップで置き換える。
/// ソースマップに対応する位置がなければ、変換後の位置を残す。
fn restore((line, column): Place, shift: u32, map: Option<&str>) -> Place {
	let column = if line == 1 {
		column.map(|column| column.saturating_sub(shift).max(1))
	} else {
		column
	};
	let position = map.and_then(|map| original_position(map, line, column));

	position.map_or((line, column), |(line, column)| (line, Some(column)))
}

#[cfg(test)]
mod tests;
