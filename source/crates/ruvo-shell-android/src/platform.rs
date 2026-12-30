//! Engine からの依頼を受け取り、処理が終わるまでためる。
//!
//! 主な機能
//! - 依頼の記録。反映は host.rs が処理の後にまとめて行う
//! - 時計、記録、クリップボード、開発サーバーへの送信

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_platform::{
	ImageId, LogLevel, OverscrollStyle, Platform, ScrollStyle, TextInput, TextSelection, Time,
};
use ruvo_protocol::EngineMessage;
use ruvo_render_cpu::ImageBatch;

use crate::control;
#[cfg(feature = "camera")]
use crate::services::Image;
use crate::services::Services;

/// Engine が処理中に出した依頼。同じ種類の依頼は最後のものだけを残す。
#[derive(Default)]
pub struct Requests {
	pub frame: bool,
	/// `Some(None)` は取り消し。
	pub wake: Option<Option<Time>>,
	/// `Some(None)` は入力の終了。
	pub text_input: Option<Option<TextInput>>,
	pub text_changed: bool,
	/// 入力欄の外で選んだ文字の位置。`Some(None)` は選択の終わり。
	pub text_selection: Option<Option<TextSelection>>,
	/// 更新の成否に応じて、表示する診断を変更する。
	pub update: Option<Result<(), String>>,
	/// 読み込みが終わり、まだ Engine に知らせていない画像。
	pub images: ImageBatch,
	/// もう使わない画像。
	pub released: Vec<ImageId>,
}

/// Android で Engine の依頼を受ける。
pub struct AndroidPlatform {
	#[cfg(any(feature = "storage", feature = "files"))]
	storage: Option<ruvo_storage::FileStorage>,
	started: Instant,
	/// `ja-JP` のような OS の言語。
	locale: Option<String>,
	/// 秘密の保存先を分ける名前。決められなければ空で、保存を断る。
	#[cfg(feature = "services")]
	secret_scope: String,
	/// 受信待ちが Java のビューを保持するため、Engine と一緒に接続を破棄する。
	#[cfg(feature = "websocket")]
	socket_session: Option<ruvo_websocket::Session>,
	requests: Rc<RefCell<Requests>>,
	services: Rc<dyn Services>,
	#[cfg(feature = "development")]
	link: Option<Rc<DevLink>>,
}

impl AndroidPlatform {
	/// OS の言語を覚え、アプリに知らせられるようにする。
	pub fn set_locale(&mut self, locale: &str) {
		self.locale = Some(locale.to_owned());
	}

	/// 依頼の置き場と、OS の機能、開発サーバーへの接続を受け取って作る。
	pub fn new(
		requests: Rc<RefCell<Requests>>,
		services: Rc<dyn Services>,
		#[cfg(feature = "development")] link: Option<Rc<DevLink>>,
		#[cfg(feature = "development")] scope: Option<&str>,
	) -> Self {
		#[cfg(any(feature = "storage", feature = "files"))]
		let storage = services.storage_directory().and_then(|base| {
			#[cfg(feature = "development")]
			{
				ruvo_storage::FileStorage::for_project(base, scope?)
			}
			#[cfg(not(feature = "development"))]
			{
				ruvo_storage::FileStorage::new(base, "app")
			}
		});

		#[cfg(all(feature = "services", feature = "development"))]
		let secret_scope = scope.unwrap_or_default().to_owned();
		#[cfg(all(feature = "services", not(feature = "development")))]
		let secret_scope = "app".to_owned();

		Self {
			locale: None,
			#[cfg(feature = "services")]
			secret_scope,
			#[cfg(feature = "websocket")]
			socket_session: None,
			#[cfg(any(feature = "storage", feature = "files"))]
			storage,
			started: Instant::now(),
			requests,
			services,
			#[cfg(feature = "development")]
			link,
		}
	}
}

impl Platform for AndroidPlatform {
	/// アプリ専用の設定だけを読み書きする。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage(&mut self) -> Option<&mut dyn ruvo_platform::StorageBackend> {
		Some(self.storage.as_mut()?)
	}

	/// `ruvo dev android` の名前を返す。
	fn name(&self) -> &str {
		"android"
	}

	/// 端より先へ動かせるようにし、動かしている間だけスクロールバーを出す。
	fn scroll_style(&self) -> ScrollStyle {
		ScrollStyle {
			overscroll: OverscrollStyle::Stretch,
			bars: true,
		}
	}

	/// 起動からの時間を返す。
	fn now(&self) -> Time {
		self.started.elapsed().as_secs_f64() * 1000.0
	}

	/// 次の画面更新で描くよう記録する。
	fn request_frame(&mut self) {
		self.requests.borrow_mut().frame = true;
	}

	/// 起こす時刻を記録する。
	fn wake_at(&mut self, time: Option<Time>) {
		self.requests.borrow_mut().wake = Some(time);
	}

	/// 開発サーバーへ送る。例外は、次の更新が成功するまで画面にも重ねる。
	#[cfg(feature = "development")]
	fn send(&mut self, message: EngineMessage) {
		message.update_diagnostic(&mut self.requests.borrow_mut().update);

		if let Some(link) = &self.link {
			link.send(&message);
		}
	}

	/// 同梱版は送る相手を持たず、利用者の画面に開発者向けの説明も出さない。
	#[cfg(not(feature = "development"))]
	fn send(&mut self, _: EngineMessage) {}

	/// logcat に出す。
	fn log(&mut self, level: LogLevel, message: &str) {
		self.services.log(level, message);
	}

	/// 編集中の欄の変化を記録する。
	fn set_text_input(&mut self, input: Option<TextInput>) {
		self.requests.borrow_mut().text_input = Some(input);
	}

	/// IME 以外が文字か選択範囲を変えたことを記録する。
	fn text_input_changed(&mut self) {
		self.requests.borrow_mut().text_changed = true;
	}

	/// 選んだ文字の位置を記録する。
	fn set_text_selection(&mut self, selection: Option<TextSelection>) {
		self.requests.borrow_mut().text_selection = Some(selection);
	}

	/// SelectionHandles.java が、つまみとメニューを出す。
	fn selects_text_by_touch(&self) -> bool {
		true
	}

	/// クリップボードを読む。
	fn read_clipboard(&mut self) -> Option<String> {
		self.services.read_clipboard()
	}

	/// Android 側に利用可能な操作を問い合わせる。
	fn device_support(&self) -> ruvo_platform::DeviceSupport {
		self.services.device_support()
	}

	/// Activity があるので、どの項目も変えられる。
	fn screen_support(&self) -> ruvo_platform::ScreenSupport {
		ruvo_platform::ScreenSupport {
			status_bar: true,
			orientation: true,
			keep_awake: true,
		}
	}

	/// 画面の設定を Java に渡す。
	fn set_screen(&mut self, options: ruvo_platform::ScreenOptions) {
		self.services.set_screen(options);
	}

	/// 起動時に受け取った OS の言語を返す。
	fn locale(&self) -> Option<String> {
		self.locale.clone()
	}

	/// OS の標準のアプリで URL を開ける。
	fn supports_open_url(&self) -> bool {
		true
	}

	/// Java 側で URL を開く。
	fn open_url(&mut self, url: &str) -> Result<(), ruvo_platform::DeviceError> {
		self.services.open_url(url)
	}

	/// クリップボードに書き、OS の拒否を SDK へ伝える。
	fn copy_text(&mut self, text: &str) -> Result<(), ruvo_platform::DeviceError> {
		self.services.write_clipboard(text)
	}

	/// 組み込んだ再生機能を返す。背面での再生は宣言していないので、Engine が止める。
	#[cfg(feature = "media")]
	fn media_support(&self) -> ruvo_platform::MediaSupport {
		ruvo_platform::MediaSupport {
			audio: cfg!(feature = "audio") && self.services.supports_media(),
			video: cfg!(feature = "video") && self.services.supports_media(),
			background: false,
		}
	}

	/// 準備を Java に頼む。
	#[cfg(feature = "media")]
	fn open_media(
		&mut self,
		id: u64,
		_kind: ruvo_platform::MediaKind,
		source: ruvo_platform::MediaSource,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.services.open_media(id, &source)
	}

	/// 開いた再生に指示する。
	#[cfg(feature = "media")]
	fn control_media(&mut self, id: u64, command: ruvo_platform::MediaCommand) {
		self.services.control_media(id, command);
	}

	/// 警告とメニューを OS の表示で出せる。
	fn dialog_support(&self) -> ruvo_platform::DialogSupport {
		ruvo_platform::DialogSupport {
			date: true,
			time: true,
			steps: true,
			color: false,
			alert: true,
			sheet: false,
			menu: true,
		}
	}

	/// 警告かメニューを開く。Java は次の番に開くので、Engine の処理中に呼び返されない。
	fn open_dialog(&mut self, request: ruvo_platform::DialogRequest) {
		self.services.open_dialog(&control::dialog(&request));
	}

	/// 開いた警告かメニューを閉じる。
	fn close_dialog(&mut self, id: u32) {
		self.services.close_dialog(id);
	}

	/// Android の部品で見せられる種類を返す。
	fn controls(&self) -> Vec<ruvo_platform::ControlSupport> {
		self.services
			.control_sizes()
			.map_or_else(Vec::new, |sizes| control::supported(&sizes))
	}

	/// 重ねる表示の位置を Java に渡す。画素への変換は Java が行う。
	fn set_overlays(&mut self, overlays: &[ruvo_platform::Overlay]) {
		#[cfg(feature = "video")]
		{
			let values: Vec<f64> = overlays
				.iter()
				.filter_map(|overlay| overlay.encode(1.0))
				.flatten()
				.collect();

			self.services.set_overlays(&values);
		}

		#[cfg(feature = "native")]
		{
			let views: Vec<serde_json::Value> = overlays
				.iter()
				.filter_map(|overlay| match &overlay.content {
					ruvo_platform::OverlayContent::Native { module, data, .. } => {
						Some(serde_json::json!({
							"node": overlay.node,
							"module": module,
							"data": data,
							"frame": control::corners(overlay.frame),
							"clip": control::corners(overlay.clip),
							"visible": overlay.visible,
						}))
					}
					_ => None,
				})
				.collect();

			self.services
				.set_native_views(&serde_json::Value::Array(views).to_string());
		}

		self.services.set_controls(&control::list(overlays));
	}

	/// 同梱時に位置取得を選んだホストでのみ Java の機能を確認する。
	#[cfg(feature = "location")]
	fn supports_location(&self) -> bool {
		self.services.supports_location()
	}

	/// 許可状態だけを照会する。
	#[cfg(feature = "location")]
	fn location_permission(
		&self,
	) -> Result<ruvo_platform::LocationPermission, ruvo_platform::DeviceError> {
		self.services.location_permission()
	}

	/// 測位の要求を次の UI 処理へ回す。
	#[cfg(feature = "location")]
	fn start_location(&mut self, token: u64) -> Result<(), ruvo_platform::DeviceError> {
		self.services.start_location(token)
	}

	/// 位置取得を待つ必要がなくなったことを通知する。
	#[cfg(feature = "location")]
	fn cancel_location(&mut self, token: u64) {
		self.services.cancel_location(token);
	}

	/// 組み込んだ機能のうち、端末で使えるものを返す。
	#[cfg(feature = "services")]
	fn service_support(&self) -> ruvo_platform::ServiceSupport {
		self.services.service_support()
	}

	/// 依頼を Java に渡す。
	#[cfg(feature = "services")]
	fn start_service(
		&mut self,
		token: u64,
		request: ruvo_platform::ServiceRequest,
	) -> Result<(), ruvo_platform::DeviceError> {
		#[cfg(feature = "websocket")]
		if matches!(request, ruvo_platform::ServiceRequest::Socket(_)) {
			self.socket_session
				.get_or_insert_with(|| ruvo_websocket::Session::for_request(token));
		}

		self.services
			.start_service(token, request, &self.secret_scope)
	}

	/// 中止を Java に伝える。
	#[cfg(feature = "services")]
	fn cancel_service(&mut self, token: u64) {
		self.services.cancel_service(token);
	}

	/// カメラを含むホストでだけ装置の有無を調べる。
	#[cfg(feature = "camera")]
	fn supports_camera(&self) -> bool {
		self.services.supports_camera()
	}

	/// 撮影画面を開く操作を Java 側に予約する。
	#[cfg(feature = "camera")]
	fn start_capture(&mut self, token: u64) -> Result<(), ruvo_platform::DeviceError> {
		self.services.start_capture(token)
	}

	/// 撮影画面の終了後に返る予定だった結果を破棄する。
	#[cfg(feature = "camera")]
	fn cancel_capture(&mut self, token: u64) {
		self.services.cancel_capture(token);
	}

	/// 画像の所有者は通常の描画処理。元のプレビューを解放した後も表示中の画素は保持する。
	#[cfg(feature = "camera")]
	fn load_camera_image(&mut self, id: ImageId, frame: &ruvo_platform::CameraFrame) {
		let image = Image {
			width: frame.width(),
			height: frame.height(),
			pixels: frame.pixels().to_vec(),
			natural: ruvo_platform::Size {
				width: frame.width().into(),
				height: frame.height().into(),
			},
		};

		self.requests.borrow_mut().images.push(id, Ok(image));
	}

	/// OS が通知に対応しているかを返す。許可状態は別途取得する。
	#[cfg(feature = "notifications")]
	fn supports_notifications(&self) -> bool {
		self.services.supports_notifications()
	}

	/// 許可の照会、確認または投稿を Java に依頼する。
	#[cfg(feature = "notifications")]
	fn start_notification(
		&mut self,
		request: ruvo_platform::NotificationRequest,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.services.start_notification(request)
	}

	/// 再読み込みや中止で保留中の処理を外す。
	#[cfg(feature = "notifications")]
	fn cancel_notification(&mut self, token: u64) {
		self.services.cancel_notification(token);
	}

	/// ウィジェットを含むアプリでだけ端末の対応を調べる。
	#[cfg(feature = "widgets")]
	fn supports_widgets(&self) -> bool {
		self.services.supports_widgets()
	}

	/// 表示データを Java に渡す。Engine を呼び返さないので、その場で終える。
	#[cfg(feature = "widgets")]
	fn update_widget(
		&mut self,
		name: &str,
		content: &str,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.services.update_widget(name, content)
	}

	/// UI スレッドからビューの触覚フィードバックを要求する。
	#[cfg(feature = "haptics")]
	fn impact(&mut self, style: ruvo_platform::Impact) -> Result<(), ruvo_platform::DeviceError> {
		self.services.impact(style)
	}

	/// バンドルの画像と撮影プレビュー以外の URL やファイルは読まない。
	fn load_image(&mut self, id: ImageId, _source: &str) {
		let result = Err(msg!("image.only_import_android").to_owned());

		self.requests.borrow_mut().images.push(id, result);
	}

	/// アプリに含まれる画像を読む。大きさは処理の後に知らせる。
	fn load_image_data(&mut self, id: ImageId, data: &[u8]) -> bool {
		self.requests
			.borrow_mut()
			.images
			.decode(id, data, |bytes| self.services.decode_image(bytes))
	}

	/// 同梱画像の中身は Engine と共有し、同時に複数の画像を読むときも複製しない。
	fn load_image_asset(&mut self, id: ImageId, data: &ruvo_platform::AssetBytes) -> bool {
		self.requests
			.borrow_mut()
			.images
			.decode(id, data.clone(), |bytes| self.services.decode_image(bytes))
	}

	/// SVG を描画命令に直す。
	#[cfg(feature = "svg")]
	fn read_svg(&mut self, data: &[u8]) -> Option<Result<ruvo_platform::VectorImage, String>> {
		Some(ruvo_svg::parse(data))
	}

	/// 使わなくなった画像を記録する。
	fn release_image(&mut self, id: ImageId) {
		self.requests.borrow_mut().released.push(id);
	}
}
