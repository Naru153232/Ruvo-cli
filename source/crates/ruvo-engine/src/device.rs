//! OS に副作用のある操作は、ホストから届いた押下や長押しごとに一度ずつだけ実行する。

use ruvo_platform::{DeviceError, Impact, JsEngine, Platform, ScriptError, Time};
use serde_json::{Value, json};

use crate::script;

/// 開いてよい URL の種類。ファイルやアプリ内の経路、空白や制御文字は渡さない。
fn openable(url: &str) -> bool {
	const SCHEMES: [&str; 5] = ["https://", "http://", "mailto:", "tel:", "sms:"];

	url.len() <= 8192
		&& url.bytes().all(|b| b.is_ascii_graphic())
		&& SCHEMES
			.iter()
			.any(|scheme| url.len() > scheme.len() && url.starts_with(scheme))
}

/// 押下中の回数制限。タイマーやモジュール評価が次の操作に持ち越すことはできない。
pub(super) struct Gesture {
	clipboard: bool,
	haptics: bool,
	prompt: bool,
}

impl Gesture {
	/// OS のイベントに対応する場合だけ、その通知の間に有効な枠を用意する。
	pub(super) fn new(pressed: bool) -> Self {
		Self {
			clipboard: pressed,
			haptics: pressed,
			prompt: pressed,
		}
	}

	/// 撮影、許可画面と通知表示に共通の、押下一回分の受付枠を取り出す。
	pub(super) fn take_prompt(&mut self) -> bool {
		std::mem::take(&mut self.prompt)
	}

	/// SDK を通らない入力でも操作の種類、引数と発生時点を確認する。
	fn execute(&mut self, platform: &mut impl Platform, args: &[Value]) -> Result<(), DeviceError> {
		let [Value::String(method), Value::String(value)] = args else {
			return Err(DeviceError::Invalid);
		};

		match method.as_str() {
			"copy" => {
				if value.len() > 65536 {
					return Err(DeviceError::TooLarge);
				}

				if value.contains('\0') {
					return Err(DeviceError::Invalid);
				}

				if !std::mem::take(&mut self.clipboard) {
					return Err(DeviceError::Denied);
				}

				platform.copy_text(value)
			}
			"open" => {
				if !openable(value) {
					return Err(DeviceError::Invalid);
				}

				if !self.take_prompt() {
					return Err(DeviceError::Denied);
				}

				platform.open_url(value)
			}
			"impact" => {
				let style = match value.as_str() {
					"light" => Impact::Light,
					"medium" => Impact::Medium,
					"heavy" => Impact::Heavy,
					"selection" => Impact::Selection,
					"success" => Impact::Success,
					"warning" => Impact::Warning,
					"error" => Impact::Error,
					_ => return Err(DeviceError::Invalid),
				};

				if !std::mem::take(&mut self.haptics) {
					return Err(DeviceError::Denied);
				}

				platform.impact(style)
			}
			_ => Err(DeviceError::Invalid),
		}
	}

	/// 呼び出し元に受付結果を伝える。コピーした文字列は通知にもログにも含めない。
	pub(super) fn request(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
		id: u64,
		args: &[Value],
	) -> Result<(), ScriptError> {
		if id == 0 || id > (1 << 53) - 1 {
			return Ok(());
		}

		let result = self.execute(platform, args).map(|()| None);

		reply(js, platform.now(), id, result)
	}
}

/// 保存と端末操作の結果を専用の経路に返し、一つの Promise だけを完了する。
pub(super) fn reply(
	js: &mut impl JsEngine,
	now: Time,
	id: u64,
	result: Result<Option<String>, DeviceError>,
) -> Result<(), ScriptError> {
	let message = match result {
		Ok(value) => json!({"id":id, "value":value}),
		Err(error) => json!({"id":id, "error":error.code()}),
	};

	script::dispatch(js, now, 0, "deviceResult", &message)?;
	Ok(())
}
