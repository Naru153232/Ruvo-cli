//! 撮影の開始、中止と完了の照合。画素はホストと Engine の中に保ち、JS へは参照だけを渡す。

use ruvo_platform::{CameraFrame, DeviceError, JsEngine, Platform, ScriptError, Time};
use serde_json::{Value, json};

use crate::device::{Gesture, reply};

/// OS の受付番号と JS の Promise の番号は別々に扱う。
struct Pending {
	id: u64,
	token: u64,
}

/// 同じアプリで最後に受け取った一枚だけを次の画像読み込みに利用できる。
#[derive(Default)]
pub(super) struct Camera {
	next: u64,
	pending: Option<Pending>,
	photo: Option<(String, CameraFrame)>,
}

impl Camera {
	/// アプリ内の画像名だけを照合する。期限切れの名前をファイルや URL として扱わない。
	pub(super) fn frame(&self, source: &str) -> Option<&CameraFrame> {
		let (name, frame) = self.photo.as_ref()?;

		(name == source).then_some(frame)
	}

	/// JS が止まったので、撮影の結果を待たない。最後の写真は表示中の画面が使う。
	pub(super) fn stop(&mut self, platform: &mut impl Platform) {
		if let Some(item) = self.pending.take() {
			platform.cancel_capture(item.token);
		}
	}

	/// 前の画面だけが使っていた写真を手放す。
	pub(super) fn forget(&mut self) {
		self.photo = None;
	}

	/// 撮影、未完了の撮影の中止と撮影後の画像の解放を区別する。
	pub(super) fn request(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
		gesture: &mut Gesture,
		id: u64,
		args: &[Value],
	) -> Result<(), ScriptError> {
		if id == 0 {
			if let [Value::String(method), Value::String(name)] = args
				&& method == "release"
				&& self.frame(name).is_some()
			{
				self.photo = None;
			}

			return Ok(());
		}

		if id > (1 << 53) - 1 {
			return Ok(());
		}

		let same = self.pending.as_ref().is_some_and(|item| item.id == id);

		if matches!(args, [Value::String(method)] if method == "cancel") {
			if same && let Some(item) = self.pending.take() {
				platform.cancel_capture(item.token);
			}

			return Ok(());
		}

		if !same && let Err(error) = self.start(platform, gesture, id, args) {
			reply(js, platform.now(), id, Err(error))?;
		}

		Ok(())
	}

	/// 利用可能なホストで、一回の押下を一度だけ使って標準の撮影操作を開始する。
	fn start(
		&mut self,
		platform: &mut impl Platform,
		gesture: &mut Gesture,
		id: u64,
		args: &[Value],
	) -> Result<(), DeviceError> {
		if !matches!(args, [Value::String(method)] if method == "capture") {
			return Err(DeviceError::Invalid);
		}

		if !platform.supports_camera() {
			return Err(DeviceError::Unavailable);
		}

		if !gesture.take_prompt() {
			return Err(DeviceError::Denied);
		}

		if self.pending.is_some() || self.next >= i64::MAX as u64 {
			return Err(DeviceError::Busy);
		}

		self.next += 1;
		platform.start_capture(self.next)?;
		self.pending = Some(Pending {
			id,
			token: self.next,
		});
		Ok(())
	}

	/// 中止、重複、前回の画面への応答を捨てる。失敗時は既存の写真を維持する。
	pub(super) fn complete(
		&mut self,
		js: &mut impl JsEngine,
		now: Time,
		token: u64,
		result: Result<CameraFrame, DeviceError>,
	) -> Result<bool, ScriptError> {
		let Some(item) = self.pending.take_if(|item| item.token == token) else {
			return Ok(false);
		};
		let result = result.map(|frame| {
			let src = format!("ruvo-photo:{token}");
			let description = json!({
				"src": src, "width": frame.width(), "height": frame.height(),
			});

			self.photo = Some((src, frame));
			Some(description.to_string())
		});

		reply(js, now, item.id, result)?;
		Ok(true)
	}
}
