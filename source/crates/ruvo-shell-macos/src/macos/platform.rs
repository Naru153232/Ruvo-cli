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
use ruvo_platform::{Cursor, ImageId, OverscrollStyle, Platform, ScrollStyle, TextInput, Time};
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
	/// 表示中にホストが入れ替わっても、古い依頼を次の画面で始めない。
	#[cfg(feature = "native")]
	pub native: std::rc::Weak<ruvo_native_apple::NativeCalls>,
	/// 描画面の上に重ねる表示。
	pub overlays: Option<OverlayList>,
	/// 撮影の依頼を、Engine が返るまで保留する。
	#[cfg(feature = "camera")]
	pub capture: ruvo_platform::PendingCapture,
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
	storage: Option<ruvo_host_apple::FileStorage>,
	started: Instant,
	#[cfg(feature = "widgets")]
	widgets: Option<ruvo_widgets_apple::Widgets>,
	requests: Rc<RefCell<Requests>>,
	#[cfg(feature = "media")]
	media: ruvo_media_apple::Players,
	#[cfg(feature = "development")]
	link: Option<Rc<DevLink>>,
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
			storage: super::build_mode::storage(),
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
	ruvo_platform::impl_queued_requests!(requests, link);
	ruvo_platform::impl_stderr_log!(link);
	ruvo_host_apple::platform_requests!(requests);

	/// このアプリ用のストレージを返す。実際のファイルは初回の操作時に作る。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage(&mut self) -> Option<&mut dyn ruvo_platform::StorageBackend> {
		Some(self.storage.as_mut()?)
	}

	/// `ruvo dev macos` の名前を返す。
	fn name(&self) -> &str {
		"macos"
	}

	#[cfg(feature = "widgets")]
	ruvo_widgets_apple::platform_widgets!(widgets);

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

	/// カーソルの形を記録する。
	fn set_cursor(&mut self, cursor: Cursor) {
		self.requests.borrow_mut().cursor = Some(cursor);
	}

	/// クリップボードを読む。
	fn read_clipboard(&mut self) -> Option<String> {
		// SAFETY: AppKit が用意する定数で、変更されない。
		let kind = unsafe { NSPasteboardTypeString };
		let text = NSPasteboard::generalPasteboard().stringForType(kind)?;

		Some(text.to_string())
	}

	#[cfg(feature = "notifications")]
	ruvo_notifications_apple::platform_notifications!(requests);

	#[cfg(feature = "media")]
	ruvo_media_apple::platform_media!(media, background = true);

	/// OS の警告、操作の一覧、メニューのうち、使える種類を返す。
	fn dialog_support(&self) -> ruvo_platform::DialogSupport {
		super::dialog::SUPPORT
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
		#[cfg(feature = "video")]
		let video = |media, fit| self.media.video_layer(media, fit);
		#[cfg(not(feature = "video"))]
		let video = |_, _| None;
		let list = ruvo_render_apple::overlays(overlays, video);

		self.requests.borrow_mut().overlays = Some(list);
	}

	#[cfg(feature = "location")]
	ruvo_location_apple::platform_location!(requests);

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

	#[cfg(feature = "services")]
	ruvo_services_apple::platform_services!(requests);

	/// カメラと利用目的の文があるかを返す。許可は求めない。
	#[cfg(feature = "camera")]
	fn supports_camera(&self) -> bool {
		super::camera::available()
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
