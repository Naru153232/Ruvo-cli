//! ホストから届く通知と非同期の要求への応答を JS に渡す。

use ruvo_platform::{JsEngine, Platform, ScriptError, TextSystem};
use serde_json::json;

use super::{Engine, LINK_BYTES};

/// 通知と直接の起動で同じ形式のリンクを受け付ける。
fn valid_link(url: &str) -> bool {
	!url.is_empty() && url.len() <= LINK_BYTES && !url.chars().any(char::is_control)
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// OSがアプリに渡したリンクを伝え、対応する画面を開いたかを返す。
	///
	/// 送り手はほかのアプリやWebページでもあり得る。形だけをここで確かめ、開いてよい
	/// 接頭辞と画面はアプリのRouterが調べる。内容は記録に出さない。
	pub fn open_link(&mut self, url: &str) -> bool {
		if !valid_link(url) {
			return false;
		}

		let opened = self.emit(0, "link", json!({ "url": url }));

		self.settle();
		opened
	}

	/// 利用者が押した通知を伝える。リンクが付いていれば、リンク起動と同じく画面を開く。
	///
	/// このアプリが出した通知かはホストが確かめる。ここでは識別子とリンクの形を確かめ、
	/// 開いてよい画面はアプリの Router が調べる。
	pub fn open_notification(&mut self, id: Option<&str>, link: Option<&str>) {
		let id = id.filter(|id| crate::notifications::valid_id(id));
		let link = link.filter(|url| valid_link(url));

		self.emit(0, "notification", json!({ "id": id, "link": link }));

		if let Some(url) = link {
			self.emit(0, "link", json!({ "url": url }));
		}

		self.settle();
	}

	/// OS 固有の機能が続けて届ける値を、アプリの `onNativeEvent` に渡す。
	///
	/// センサーの値、通信状態の変化、購入の更新などに使う。名前と大きさを確かめ、
	/// JSON として読めない値は捨てる。中身は記録に出さない。
	pub fn native_event(&mut self, module: &str, name: &str, data: &str) {
		let named = |text: &str| {
			!text.is_empty()
				&& text.len() <= ruvo_platform::NATIVE_NAME_BYTES
				&& text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
		};

		if !named(module) || !named(name) || data.len() > ruvo_platform::NATIVE_ARGS_BYTES {
			return;
		}

		let Ok(data) = serde_json::from_str::<serde_json::Value>(data) else {
			return;
		};

		self.emit(
			0,
			"native",
			json!({ "module": module, "name": name, "data": data }),
		);
		self.settle();
	}

	/// 同じ画面から要求された一件分の概算位置だけを引き渡す。
	pub fn complete_location(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::LocationFix, ruvo_platform::DeviceError>,
	) {
		let delivered = self
			.location
			.complete(&mut self.js, self.platform.now(), token, result);

		self.finish_request(delivered);
	}

	/// ホストが UI スレッドで通信や保存などの結果を返す。中止した依頼の結果は捨てる。
	pub fn complete_service(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::ServiceReply, ruvo_platform::DeviceError>,
	) {
		if self.remote_images.owns(token) {
			self.finish_remote_image(token, result);
			return self.settle();
		}

		let delivered = self
			.services
			.complete(&mut self.js, self.platform.now(), token, result);

		self.finish_request(delivered);
	}

	/// ホストが UI スレッドで再生の変化を伝える。閉じた後に届いたものは捨てる。
	pub fn media_event(&mut self, id: u64, event: ruvo_platform::MediaEvent) {
		match self
			.media
			.event(&mut self.platform, &mut self.js, id, event)
		{
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.drop_closed_overlays();
		self.collect_and_report(false);
		self.settle();
	}

	/// 閉じた動画の表示が残っていれば、次の画面で外す。
	pub(super) fn drop_closed_overlays(&mut self) {
		let is_stale = self.overlays.iter().any(|overlay| match &overlay.content {
			ruvo_platform::OverlayContent::Video { media, .. } => !self.media.is_video(*media),
			ruvo_platform::OverlayContent::Native { .. }
			| ruvo_platform::OverlayContent::Control(_)
			| ruvo_platform::OverlayContent::Glass { .. } => false,
		});

		if is_stale {
			self.dirty = true;
		}
	}

	/// 照合に成功した撮影結果だけを一度 JS に伝え、応答後の描画を予約する。
	pub fn complete_capture(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::CameraFrame, ruvo_platform::DeviceError>,
	) {
		let delivered = self
			.camera
			.complete(&mut self.js, self.platform.now(), token, result);

		self.finish_request(delivered);
	}

	/// ホストが UI スレッドで通知結果を返す。中止後の古い応答では JS を起こさない。
	pub fn complete_notification(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::NotificationOutcome, ruvo_platform::DeviceError>,
	) {
		let delivered =
			self.notifications
				.complete(&mut self.js, self.platform.now(), token, result);

		self.finish_request(delivered);
	}

	/// 中止・重複の応答は捨て、アプリに届いたときだけ処理を進める。
	fn finish_request(&mut self, result: Result<bool, ScriptError>) {
		match result {
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.collect_and_report(false);
		self.settle();
	}
}
