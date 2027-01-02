//! アプリのJavaScriptを動かすエンジンとの境界。
//!
//! モジュールの管理、タイマー、console、`__ruvo` は、Engineが持つ共通のJSが用意する。
//! そのためホストが実装するのは「評価する」「文字列で呼ぶ」の2つだけでよい。
//! QuickJS、JavaScriptCore、ブラウザ自身のJSのどれでも同じ動きになる。

pub use ruvo_protocol::LogLevel;
use ruvo_protocol::StackFrame;

/// JSが決める要素の番号。`0` はアプリ全体を表す。
pub type NodeId = u64;

pub trait JsEngine {
	/// グローバルでスクリプトを評価する。`name` はエラーの位置に使う。
	fn eval(&mut self, name: &str, source: &str) -> Result<(), ScriptError>;

	/// `globalThis.__ruvoHost[function](argument)` を呼び、返された文字列を受け取る。
	/// `this` は `__ruvoHost` とし、文字列以外の戻り値は空文字列にする。例外はエラーを返す。
	///
	/// Promiseの処理を同期で進められるエンジンは、戻る前にすべて進める。
	/// 進められないブラウザは、`globalThis.__ruvoWake` に関数を入れておく。Engineの外で
	/// JSが画面を変えるとそれが呼ばれるので、[`Event::Wake`](crate::Event::Wake) を送る。
	fn call(&mut self, function: &str, argument: &str) -> Result<String, ScriptError>;

	/// 中断で環境を破棄したか。次の評価は空の環境で始まるので、共通の土台から読み直す。
	fn needs_restart(&self) -> bool {
		false
	}

	/// 使われていないメモリを集める。
	fn collect_garbage(&mut self) {}
}

/// アプリのコードで起きたエラー。行と列は1から数え、受け取ったコードの中の位置を表す。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptError {
	pub message: String,
	pub module: Option<String>,
	pub line: Option<u32>,
	pub column: Option<u32>,
	/// 内側から順に並べた呼び出し。分からなければ空にする。
	pub stack: Vec<StackFrame>,
}
