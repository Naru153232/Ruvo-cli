//! Engine からの依頼を受け取る。
//!
//! 主な機能
//! - 依頼をためる。AppKit への反映は、Engine の処理が終わってから requests.rs が行う
//! - 時計、記録、クリップボード、開発サーバーへの送信
//!
//! AppKit は IME の処理の途中などに、入力中の文字を同期で読み返す。Engine の処理中に
//! AppKit を動かすと Engine を二重に借用してしまうため、必ず後から反映する。

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
#[cfg(feature = "haptics")]
use objc2_app_kit::{
	NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime,
	NSHapticFeedbackPerformer,
};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_platform::{
	Cursor, ImageId, LogLevel, OverscrollStyle, Platform, ScrollStyle, TextInput, Time,
};
use ruvo_protocol::EngineMessage;
#[cfg(feature = "camera")]
use ruvo_render_cpu::DecodedImage as Picture;
use ruvo_render_cpu::ImageBatch;

use super::picture::decode;

/// 動画の表示に使うレイヤー。部品では None。
#[cfg(feature = "video")]
pub type OverlayLayer = Option<objc2::rc::Retained<objc2_quartz_core::CALayer>>;
#[cfg(not(feature = "video"))]
pub type OverlayLayer = Option<()>;

/// 重ねる表示の一覧。
pub type OverlayList = Vec<(ruvo_platform::Overlay, OverlayLayer)>;

/// Engine が処理中に出した依頼。同じ種類の依頼は最後のものだけを残す。
#[derive(Default)]
pub struct Requests {
	pub frame: bool,
	/// OS への依頼を Engine が返るまで保留する。
	#[cfg(feature = "notifications")]
	pub notification: Option<ruvo_platform::NotificationRequest>,
	/// アプリが決めたウィンドウの設定。
	pub window: Option<ruvo_platform::WindowOptions>,
	/// アプリが加えるメニュー。
	pub menu: Option<Vec<ruvo_platform::Menu>>,
	/// 一回だけの位置取得を、Engine が返るまで保留する。
	#[cfg(feature = "location")]
	pub location: Option<u64>,
	/// 通信、機密情報、生体認証、共有の依頼。続けて届くので、すべて残す。
	#[cfg(feature = "services")]
	pub services: ruvo_services_apple::Queue,
	/// 描画面の上に重ねる表示。
	pub overlays: Option<OverlayList>,
	/// 撮影の依頼を、Engine が返るまで保留する。
	#[cfg(feature = "camera")]
	pub capture: Option<u64>,
	/// 受け取りを中止した撮影。
	#[cfg(feature = "camera")]
	pub capture_cancelled: Option<u64>,
	/// 開く警告、操作の一覧、メニュー。続けて届くので、すべて残す。
	pub dialogs: Vec<ruvo_platform::DialogRequest>,
	/// 答えを待たずに閉じる表示の番号。
	pub closed_dialogs: Vec<u32>,
	/// `Some(None)` は取り消し。
	pub wake: Option<Option<Time>>,
	/// `Some(None)` は入力の終了。
	pub text_input: Option<Option<TextInput>>,
	pub cursor: Option<Cursor>,
	/// 読み込みを頼まれた画像と、その結果。
	pub images: ImageBatch,
	/// 使わなくなった画像。
	pub released: Vec<ImageId>,
	/// 更新を反映できたか、できなかった理由。
	pub update: Option<Result<(), String>>,
}

/// macOS で Engine の依頼を受ける。
pub struct MacPlatform {
	#[cfg(any(feature = "storage", feature = "files"))]
	storage: Option<ruvo_storage::FileStorage>,
	started: Instant,
	#[cfg(feature = "widgets")]
	widgets: Option<ruvo_widgets_apple::Widgets>,
	requests: Rc<RefCell<Requests>>,
	#[cfg(feature = "media")]
	media: ruvo_media_apple::Players,
	#[cfg(feature = "development")]
	link: Option<Rc<DevLink>>,
}

/// OS が管理するアプリ用保存先を選び、開発時のプロジェクトと同梱版を分ける。
#[cfg(any(feature = "storage", feature = "files"))]
fn storage() -> Option<ruvo_storage::FileStorage> {
	let base = std::path::PathBuf::from(objc2_foundation::NSHomeDirectory().to_string())
		.join("Library/Application Support");

	#[cfg(feature = "development")]
	{
		let scope = std::env::var(ruvo_protocol::STORAGE_SCOPE_ENV).ok()?;

		ruvo_storage::FileStorage::for_project(base, &scope)
	}
	#[cfg(not(feature = "development"))]
	{
		let id = objc2_foundation::NSBundle::mainBundle().bundleIdentifier()?;

		ruvo_storage::FileStorage::new(base, &format!("app-{id}"))
	}
}

impl MacPlatform {
	/// 依頼の置き場と、開発サーバーへの接続を受け取って作る。
	pub fn new(
		requests: Rc<RefCell<Requests>>,
		#[cfg(feature = "media")] media: ruvo_media_apple::Players,
		#[cfg(feature = "development")] link: Option<Rc<DevLink>>,
	) -> Self {
		Self {
			started: Instant::now(),
			#[cfg(any(feature = "storage", feature = "files"))]
			storage: storage(),
			#[cfg(feature = "widgets")]
			widgets: ruvo_widgets_apple::Widgets::new(),
			requests,
			#[cfg(feature = "media")]
			media,
			#[cfg(feature = "development")]
			link,
		}
	}
}

impl Platform for MacPlatform {
	/// このアプリ用のストレージを返す。実際のファイルは初回の操作時に作る。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage(&mut self) -> Option<&mut dyn ruvo_platform::StorageBackend> {
		Some(self.storage.as_mut()?)
	}

	/// `ruvo dev macos` の名前を返す。
	fn name(&self) -> &str {
		"macos"
	}

	/// ウィジェットを持つ同梱版で、OS も対応するか。
	#[cfg(feature = "widgets")]
	fn supports_widgets(&self) -> bool {
		self.widgets.is_some()
	}

	/// 表示データを保存して、描き直しを頼む。Engine を呼び返さないので、その場で終える。
	#[cfg(feature = "widgets")]
	fn update_widget(
		&mut self,
		name: &str,
		content: &str,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.widgets
			.as_ref()
			.ok_or(ruvo_platform::DeviceError::Unavailable)?
			.update(name, content)
	}

	/// 端より先へ動かせるようにし、動かしている間だけスクロールバーを出す。
	fn scroll_style(&self) -> ScrollStyle {
		ScrollStyle {
			overscroll: OverscrollStyle::Bounce,
			bars: true,
		}
	}

	/// 起動からの時間を返す。Mac が眠っている間は進まない。
	fn now(&self) -> Time {
		self.started.elapsed().as_secs_f64() * 1000.0
	}

	/// ウィンドウの題名、大きさ、全画面を変えられる。
	fn supports_window(&self) -> bool {
		true
	}

	/// ウィンドウの設定を、Engine の処理が終わってから反映する。
	fn set_window(&mut self, options: ruvo_platform::WindowOptions) {
		self.requests.borrow_mut().window = Some(options);
	}

	/// メニューバーにメニューを加えられる。
	fn supports_menu(&self) -> bool {
		true
	}

	/// 加えるメニューを、Engine の処理が終わってから反映する。
	fn set_menu(&mut self, menus: Vec<ruvo_platform::Menu>) {
		self.requests.borrow_mut().menu = Some(menus);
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

	/// 標準エラー出力に書く。`ruvo dev` につないでいる間は、同じ内容を CLI が端末の名前を
	/// 付けて表示するので書かない。
	fn log(&mut self, level: LogLevel, message: &str) {
		#[cfg(feature = "development")]
		if self.link.as_ref().is_some_and(|link| link.is_connected()) {
			return;
		}

		eprintln!("[{}] {message}", level.name());
	}

	/// カーソルの形を記録する。
	fn set_cursor(&mut self, cursor: Cursor) {
		self.requests.borrow_mut().cursor = Some(cursor);
	}

	/// 編集中の欄の変化を記録する。
	fn set_text_input(&mut self, input: Option<TextInput>) {
		self.requests.borrow_mut().text_input = Some(input);
	}

	/// クリップボードを読む。
	fn read_clipboard(&mut self) -> Option<String> {
		// SAFETY: AppKit が用意する定数で、変更されない。
		let kind = unsafe { NSPasteboardTypeString };
		let text = NSPasteboard::generalPasteboard().stringForType(kind)?;

		Some(text.to_string())
	}

	/// 通知センターを利用できるバンドルかを調べる。許可確認は行わない。
	#[cfg(feature = "notifications")]
	fn supports_notifications(&self) -> bool {
		ruvo_notifications_apple::available()
	}

	/// OS からの再入を避けるため、ほかの画面操作と同じように一度預かる。
	#[cfg(feature = "notifications")]
	fn start_notification(
		&mut self,
		request: ruvo_platform::NotificationRequest,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.requests.borrow_mut().notification = Some(request);
		Ok(())
	}

	/// OS に届く前の中止。処理開始後も所有者の消滅を確認する。
	#[cfg(feature = "notifications")]
	fn cancel_notification(&mut self, token: u64) {
		self.requests
			.borrow_mut()
			.notification
			.take_if(|request| request.token == token);
	}

	/// 組み込んだ再生機能を返す。背面のウィンドウでも再生を続ける。
	#[cfg(feature = "media")]
	fn media_support(&self) -> ruvo_platform::MediaSupport {
		ruvo_platform::MediaSupport {
			audio: cfg!(feature = "audio"),
			video: cfg!(feature = "video"),
			background: true,
		}
	}

	/// 準備を始める。AVPlayer は Engine を呼び返さないので、処理の途中でも扱える。
	#[cfg(feature = "media")]
	fn open_media(
		&mut self,
		id: u64,
		_kind: ruvo_platform::MediaKind,
		source: ruvo_platform::MediaSource,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.media.open(id, source)
	}

	/// 開いた再生に指示する。
	#[cfg(feature = "media")]
	fn control_media(&mut self, id: u64, command: ruvo_platform::MediaCommand) {
		self.media.control(id, command);
	}

	/// OS の警告、操作の一覧、メニューのうち、使える種類を返す。
	fn dialog_support(&self) -> ruvo_platform::DialogSupport {
		super::dialog::SUPPORT
	}

	/// 表示を開く依頼を、Engine の処理が終わるまで預かる。
	fn open_dialog(&mut self, request: ruvo_platform::DialogRequest) {
		self.requests.borrow_mut().dialogs.push(request);
	}

	/// 開いた表示を閉じる。まだ預かっているだけなら、依頼を捨てる。
	fn close_dialog(&mut self, id: u32) {
		let mut requests = self.requests.borrow_mut();

		requests.dialogs.retain(|request| request.id != id);
		requests.closed_dialogs.push(id);
	}

	/// AppKit の部品で見せられる種類を返す。
	fn controls(&self) -> Vec<ruvo_platform::ControlSupport> {
		objc2::MainThreadMarker::new().map_or_else(Vec::new, super::control::supported)
	}

	/// macOS 26 以降なら、OS のガラスを使える。
	fn supports_glass(&self) -> bool {
		objc2::runtime::AnyClass::get(c"NSGlassEffectView").is_some()
	}

	/// 映すレイヤーを用意し、ビューへの反映は Engine の処理が終わってから行う。
	fn set_overlays(&mut self, overlays: &[ruvo_platform::Overlay]) {
		let list = overlays
			.iter()
			.filter_map(|overlay| {
				let layer = match &overlay.content {
					#[cfg(feature = "video")]
					ruvo_platform::OverlayContent::Video { media, fit, .. } => {
						Some(self.media.video_layer(*media, *fit)?)
					}
					#[cfg(not(feature = "video"))]
					ruvo_platform::OverlayContent::Video { .. } => return None,
					ruvo_platform::OverlayContent::Native { .. }
					| ruvo_platform::OverlayContent::Control(_)
					| ruvo_platform::OverlayContent::Glass { .. } => None,
				};

				Some((overlay.clone(), layer))
			})
			.collect();

		self.requests.borrow_mut().overlays = Some(list);
	}

	/// 目的の説明を持つ同梱版だけが対応する。共用の開発ホストには説明を入れない。
	#[cfg(feature = "location")]
	fn supports_location(&self) -> bool {
		ruvo_location_apple::available()
	}

	/// 許可画面も測位も始めずに、今の許可状態だけを返す。
	#[cfg(feature = "location")]
	fn location_permission(
		&self,
	) -> Result<ruvo_platform::LocationPermission, ruvo_platform::DeviceError> {
		ruvo_location_apple::permission()
	}

	/// ほかの依頼と同じように一度預かり、Engine の処理が終わってから始める。
	#[cfg(feature = "location")]
	fn start_location(&mut self, token: u64) -> Result<(), ruvo_platform::DeviceError> {
		self.requests.borrow_mut().location = Some(token);
		Ok(())
	}

	/// 預かったままの依頼も、許可待ちや測位中の依頼も取り消す。
	#[cfg(feature = "location")]
	fn cancel_location(&mut self, token: u64) {
		self.requests
			.borrow_mut()
			.location
			.take_if(|waiting| *waiting == token);
		ruvo_location_apple::cancel(token);
	}

	/// 組み込んだ機能のうち、この端末とアプリの設定で使えるものを返す。
	#[cfg(feature = "services")]
	fn service_support(&self) -> ruvo_platform::ServiceSupport {
		#[allow(unused_mut)]
		let mut support = ruvo_services_apple::service_support!();

		#[cfg(feature = "mac")]
		{
			support.native = super::features::modules();
		}

		support
	}

	/// ほかの依頼と同じように一度預かり、Engine の処理が終わってから始める。
	#[cfg(feature = "services")]
	fn start_service(
		&mut self,
		token: u64,
		request: ruvo_platform::ServiceRequest,
	) -> Result<(), ruvo_platform::DeviceError> {
		self.requests.borrow_mut().services.push(token, request);
		Ok(())
	}

	/// 預かったままの依頼を捨て、始めた処理も止める。
	#[cfg(feature = "services")]
	fn cancel_service(&mut self, token: u64) {
		self.requests.borrow_mut().services.cancel(token);

		#[cfg(feature = "native")]
		ruvo_native_apple::cancel(token);
	}

	/// カメラと利用目的の文があるかを返す。許可は求めない。
	#[cfg(feature = "camera")]
	fn supports_camera(&self) -> bool {
		super::camera::available()
	}

	/// 撮影画面は Engine の処理が終わってから開く。
	#[cfg(feature = "camera")]
	fn start_capture(&mut self, token: u64) -> Result<(), ruvo_platform::DeviceError> {
		self.requests.borrow_mut().capture = Some(token);
		Ok(())
	}

	/// まだ開いていなければ依頼を取り下げ、許可待ちの撮影も止める。
	#[cfg(feature = "camera")]
	fn cancel_capture(&mut self, token: u64) {
		let mut requests = self.requests.borrow_mut();

		if requests.capture.take_if(|item| *item == token).is_none() {
			requests.capture_cancelled = Some(token);
		}
	}

	/// 撮影した一枚を、同梱画像と同じ経路で描画側へ渡す。
	#[cfg(feature = "camera")]
	fn load_camera_image(&mut self, id: ImageId, frame: &ruvo_platform::CameraFrame) {
		let size = ruvo_platform::Size {
			width: frame.width().into(),
			height: frame.height().into(),
		};
		let picture = Picture {
			width: frame.width(),
			height: frame.height(),
			pixels: frame.pixels().to_vec(),
			natural: size,
		};

		self.requests.borrow_mut().images.push(id, Ok(picture));
	}

	/// キーボード操作と SDK の両方から標準の書き込みを使う。
	fn device_support(&self) -> ruvo_platform::DeviceSupport {
		ruvo_platform::DeviceSupport {
			clipboard_write: true,
			// 感圧トラックパッドの有無を調べる API はない。なければ OS が何もしない。
			haptics: cfg!(feature = "haptics"),
		}
	}

	/// 感圧トラックパッドの短い感触に置き換える。強さは OS が持つ三種類に寄せる。
	#[cfg(feature = "haptics")]
	fn impact(&mut self, style: ruvo_platform::Impact) -> Result<(), ruvo_platform::DeviceError> {
		use ruvo_platform::Impact;
		let pattern = match style {
			Impact::Light | Impact::Selection => NSHapticFeedbackPattern::Alignment,
			Impact::Medium | Impact::Success => NSHapticFeedbackPattern::Generic,
			Impact::Heavy | Impact::Warning | Impact::Error => NSHapticFeedbackPattern::LevelChange,
		};

		NSHapticFeedbackManager::defaultPerformer()
			.performFeedbackPattern_performanceTime(pattern, NSHapticFeedbackPerformanceTime::Now);
		Ok(())
	}

	/// 利用者が最も優先する言語を返す。
	fn locale(&self) -> Option<String> {
		objc2_foundation::NSLocale::preferredLanguages()
			.firstObject()
			.map(|language| language.to_string())
	}

	/// OS の標準のアプリで URL を開ける。
	fn supports_open_url(&self) -> bool {
		true
	}

	/// NSWorkspace に URL を渡す。
	fn open_url(&mut self, url: &str) -> Result<(), ruvo_platform::DeviceError> {
		let text = NSString::from_str(url);
		// SAFETY: クラスと引数の型は Foundation と AppKit の宣言のとおりで、メインスレッドで呼ぶ。
		let opened = unsafe {
			let target: Option<Retained<AnyObject>> =
				msg_send![class!(NSURL), URLWithString: &*text];
			let Some(target) = target else {
				return Err(ruvo_platform::DeviceError::Invalid);
			};
			let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
			let opened: bool = msg_send![&*workspace, openURL: &*target];

			opened
		};

		opened
			.then_some(())
			.ok_or(ruvo_platform::DeviceError::Denied)
	}

	/// クリップボードに書く。AppKit が受理しなければ成功にしない。
	fn copy_text(&mut self, text: &str) -> Result<(), ruvo_platform::DeviceError> {
		// SAFETY: AppKit が用意する定数で、変更されない。
		let kind = unsafe { NSPasteboardTypeString };
		let board = NSPasteboard::generalPasteboard();

		board.clearContents();
		board
			.setString_forType(&NSString::from_str(text), kind)
			.then_some(())
			.ok_or(ruvo_platform::DeviceError::Denied)
	}

	/// `import` していない画像は、まだ読み込めないことを返す。
	fn load_image(&mut self, id: ImageId, _source: &str) {
		let reason = msg!("image.only_import_macos").to_owned();

		self.requests.borrow_mut().images.push(id, Err(reason));
	}

	/// アプリに含まれる画像を展開する。結果は、Engine の処理が終わってから返す。
	fn load_image_data(&mut self, id: ImageId, data: &[u8]) -> bool {
		self.requests.borrow_mut().images.decode(id, data, decode)
	}

	/// 同梱画像の中身は Engine と共有し、同時に複数の画像を読むときも複製しない。
	fn load_image_asset(&mut self, id: ImageId, data: &ruvo_platform::AssetBytes) -> bool {
		self.requests
			.borrow_mut()
			.images
			.decode(id, data.clone(), decode)
	}

	/// SVG を描画命令に直す。
	#[cfg(feature = "svg")]
	fn read_svg(&mut self, data: &[u8]) -> Option<Result<ruvo_platform::VectorImage, String>> {
		Some(ruvo_svg::parse(data))
	}

	/// 解放する画像を記録する。
	fn release_image(&mut self, id: ImageId) {
		self.requests.borrow_mut().released.push(id);
	}
}
