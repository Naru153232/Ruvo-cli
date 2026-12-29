//! ブラウザ自身の JS でアプリを動かす [`JsEngine`]。

use ruvo_platform::msg;
use ruvo_platform::{JsEngine, ScriptError};

use super::ffi;

/// エラーの各項目を区切る文字。`web/script-host.js` と一致させること。
const SEPARATOR: char = '\u{1f}';

pub struct BrowserJs;

impl JsEngine for BrowserJs {
	/// ページのグローバルで評価する。
	#[cfg(not(feature = "packaged"))]
	fn eval(&mut self, name: &str, source: &str) -> Result<(), ScriptError> {
		ffi::js_eval(name, source).map_err(|error| parse_error(&error))
	}

	/// 配布時は同梱のモジュールだけを使い、外部のコードは評価しない。
	#[cfg(feature = "packaged")]
	fn eval(&mut self, _: &str, _: &str) -> Result<(), ScriptError> {
		Err(ScriptError {
			message: msg!("app.bundled_only").into(),
			..Default::default()
		})
	}

	/// 共通の JS の関数を呼ぶ。Promise の続きは、ここから戻った後にブラウザが進める。
	fn call(&mut self, function: &str, argument: &str) -> Result<String, ScriptError> {
		ffi::js_call(function, argument).map_err(|error| parse_error(&error))
	}
}

/// 文、モジュール、行、列の順に並んだ文字列を読む。
fn parse_error(text: &str) -> ScriptError {
	let mut fields = text.split(SEPARATOR);
	let mut next = || fields.next().filter(|field| !field.is_empty());

	ScriptError {
		message: next().unwrap_or(msg!("error.unknown")).to_owned(),
		module: next().map(str::to_owned),
		line: next().and_then(|line| line.parse().ok()),
		column: next().and_then(|column| column.parse().ok()),
		..ScriptError::default()
	}
}
