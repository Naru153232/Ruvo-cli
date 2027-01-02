//! 位置の取得を押下ごとに一件だけ許し、古い応答を次の画面へ配送しない。

use ruvo_platform::{
	DeviceError, JsEngine, LocationFix, LocationPermission, Platform, ScriptError, Time,
};
use serde_json::{Value, json};

use crate::device::{Gesture, reply};

/// JS が使う番号とホストの一回限りの番号を分離する。位置そのものは保持しない。
struct Pending {
	id: u64,
	token: u64,
}

#[derive(Default)]
pub(super) struct Location {
	next: u64,
	pending: Option<Pending>,
}

impl Location {
	/// 照会だけなら OS の確認画面を出さず、利用者の操作を消費しない。
	pub(super) fn request(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
		gesture: &mut Gesture,
		id: u64,
		args: &[Value],
	) -> Result<(), ScriptError> {
		if id == 0 || id > (1 << 53) - 1 {
			return Ok(());
		}

		let same = self.pending.as_ref().is_some_and(|item| item.id == id);

		if matches!(args, [Value::String(s)] if s == "cancel") {
			if same && let Some(item) = self.pending.take() {
				platform.cancel_location(item.token);
			}

			return Ok(());
		}

		if same {
			return Ok(());
		}

		let outcome = match args {
			[Value::String(s)] if s == "query" => {
				platform.location_permission().map(|permission| {
					let state = match permission {
						LocationPermission::Granted => "granted",
						LocationPermission::Denied => "denied",
						LocationPermission::Prompt => "prompt",
						LocationPermission::Unknown => "unknown",
					};

					Some(state.to_owned())
				})
			}
			[Value::String(s)] if s == "current" => match self.start(platform, gesture, id) {
				Ok(()) => return Ok(()),
				Err(error) => Err(error),
			},
			_ => Err(DeviceError::Invalid),
		};

		reply(js, platform.now(), id, outcome)
	}

	/// ホストが受け付けたときだけ待機を開始する。
	fn start(
		&mut self,
		platform: &mut impl Platform,
		gesture: &mut Gesture,
		id: u64,
	) -> Result<(), DeviceError> {
		if !platform.supports_location() {
			return Err(DeviceError::Unavailable);
		}

		if !gesture.take_prompt() {
			return Err(DeviceError::Denied);
		}

		if self.pending.is_some() || self.next >= i64::MAX as u64 {
			return Err(DeviceError::Busy);
		}

		self.next += 1;
		platform.start_location(self.next)?;
		self.pending = Some(Pending {
			id,
			token: self.next,
		});
		Ok(())
	}

	/// JS が止まったので、受け取る先のない測位をやめる。
	pub(super) fn stop(&mut self, platform: &mut impl Platform) {
		if let Some(item) = self.pending.take() {
			platform.cancel_location(item.token);
		}
	}

	/// 背面に移ったら SDK を経由しない要求も止める。
	pub(super) fn pause(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
	) -> Result<(), ScriptError> {
		if let Some(item) = self.pending.take() {
			platform.cancel_location(item.token);
			reply(js, platform.now(), item.id, Err(DeviceError::Cancelled))?;
		}

		Ok(())
	}

	/// 番号の合う一件だけを JS に渡す。重複した結果のために画面を起こさない。
	pub(super) fn complete(
		&mut self,
		js: &mut impl JsEngine,
		now: Time,
		token: u64,
		result: Result<LocationFix, DeviceError>,
	) -> Result<bool, ScriptError> {
		let Some(item) = self.pending.take_if(|item| item.token == token) else {
			return Ok(false);
		};
		let value = result.map(|fix| {
			let (latitude, longitude, accuracy, timestamp) = fix.into_parts();

			Some(
				json!({
					"latitude": latitude, "longitude": longitude,
					"accuracy": accuracy, "timestamp": timestamp,
				})
				.to_string(),
			)
		});

		reply(js, now, item.id, value)?;
		Ok(true)
	}
}
