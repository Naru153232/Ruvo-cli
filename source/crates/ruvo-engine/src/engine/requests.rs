//! JS から届くホスト向けの要求を振り分ける。要素ツリーの変更は呼び出し元が扱う。

use base64::{Engine as _, prelude::BASE64_STANDARD};
use ruvo_platform::{DeviceError, JsEngine, LogLevel, Platform, ScriptError, TextSystem};
use serde_json::{Value, json};

use super::{Engine, HTTP_REFUSED};
use crate::device::Gesture;

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// UI ツリーの操作なら false を返す。同じ押下による要求には同じ Gesture を渡す。
	pub(super) fn accept_request(
		&mut self,
		kind: &str,
		target: u64,
		args: &[Value],
		gesture: &mut Gesture,
	) -> bool {
		let platform = &mut self.platform;
		let js = &mut self.js;
		let result = match kind {
			"device" => gesture.request(platform, js, target, args),
			"location" => self.location.request(platform, js, gesture, target, args),
			"camera" => self.camera.request(platform, js, gesture, target, args),
			"notification" => self
				.notifications
				.request(platform, js, gesture, target, args),
			"storage" => crate::storage::request(platform, js, target, args),
			"widget" => crate::widgets::request(platform, js, &self.styles, target, args),
			"service" => self.request_service(gesture, target, args),
			"media" => {
				let result = self.media.request(platform, js, &self.assets, target, args);

				if std::mem::take(&mut self.media.refused_http) {
					self.log(LogLevel::Error, HTTP_REFUSED);
				}

				self.drop_closed_overlays();
				result
			}
			"dialog" => self.request_dialog(target, args.first()),
			_ => return self.configure_host(kind, args.first()),
		};

		self.recovery.note_request(kind, target);

		if let Err(error) = result {
			self.report(&error, None);
		}

		true
	}

	/// ホスト自身の表示設定。未知の種類はここでは扱わない。
	fn configure_host(&mut self, kind: &str, value: Option<&Value>) -> bool {
		match kind {
			"screen" => {
				if let Some(options) = value.and_then(crate::screen::parse) {
					self.platform.set_screen(options);
				}
			}
			"window" => {
				if let Some(options) = value.and_then(crate::window::parse) {
					self.platform.set_window(options);
				}
			}
			"menu" => {
				if let Some(menus) = value.and_then(crate::menu::parse) {
					self.platform.set_menu(menus);
				}
			}
			_ => return false,
		}

		self.recovery.note_setting(kind);
		true
	}

	/// 素材は Engine が持っているので OS に頼まず、その場で返す。
	fn request_service(
		&mut self,
		gesture: &mut Gesture,
		target: u64,
		args: &[Value],
	) -> Result<(), ScriptError> {
		if let [Value::String(method), Value::String(source)] = args
			&& method == "readAsset"
		{
			let data = source
				.strip_prefix(ruvo_protocol::ASSET_PREFIX)
				.and_then(|id| self.assets.get(id))
				.map(|bytes| Some(BASE64_STANDARD.encode(&**bytes)))
				.ok_or(DeviceError::Io);

			return crate::device::reply(&mut self.js, self.platform.now(), target, data);
		}

		let result = self
			.services
			.request(&mut self.platform, &mut self.js, gesture, target, args);

		if std::mem::take(&mut self.services.refused_http) {
			self.log(LogLevel::Error, HTTP_REFUSED);
		}

		result
	}

	/// 受理できなかったダイアログも中止で完了させる。利用者の押下としては扱わず、
	/// 応答からの操作は現在の収集ループで受け取る。ここで収集を再帰させない。
	fn request_dialog(&mut self, target: u64, value: Option<&Value>) -> Result<(), ScriptError> {
		let id = u32::try_from(target)
			.ok()
			.filter(|&id| id != crate::dialog::DIAGNOSTIC_ID);

		if let Some(id) = id {
			let Some(value) = value.filter(|value| !value.is_null()) else {
				self.recovery.close_dialog(id);
				self.platform.close_dialog(id);
				return Ok(());
			};

			if let Some(mut request) = crate::dialog::parse(id, value)
				&& (request.kind != ruvo_platform::DialogKind::Popover
					|| self.platform.dialog_support().popover)
			{
				if request.kind == ruvo_platform::DialogKind::Menu {
					self.resolve_menu_icons(&mut request.buttons);
				}

				self.recovery.open_dialog(id);
				self.platform.open_dialog(request);
				return Ok(());
			}
		}

		let payload = json!({ "id": target, "button": null, "text": "" });

		crate::script::dispatch(&mut self.js, self.platform.now(), 0, "dialog", &payload)?;
		Ok(())
	}
}
