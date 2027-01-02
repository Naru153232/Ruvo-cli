//! Engine からの依頼を受け取る。
//!
//! 主な機能
//! - 依頼をためる。UIKit への反映は、Engine の処理が終わってから controller.rs が行う
//! - 時計、記録、クリップボード、開発サーバーへの送信
//!
//! UIKit はキーボードを出す途中などに、入力中の文字を同期で読み返す。Engine の処理中に
//! UIKit を動かすと Engine を二重に借用してしまうため、必ず後から反映する。

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[cfg(feature = "haptics")]
use objc2_core_haptics::{CHHapticDeviceCapability, CHHapticEngine};
use objc2_foundation::NSString;
use objc2_ui_kit::UIPasteboard;
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_platform::{ImageId, OverscrollStyle, Platform, ScrollStyle, TextInput, Time};
use ruvo_render_cpu::ImageBatch;
use ruvo_shell_ios::decoding::{Decode, Decoding};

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
	/// 位置を求める依頼。
	#[cfg(feature = "location")]
	pub location: Option<u64>,
	/// 通信、機密情報、生体認証、共有の依頼。続けて届くので、すべて残す。
	#[cfg(feature = "services")]
	pub services: ruvo_services_apple::Queue,
	/// 表示中にホストが入れ替わっても、古い依頼を次の画面で始めない。
	#[cfg(feature = "native")]
	pub native: std::rc::Weak<ruvo_native_apple::NativeCalls>,
	/// 新しい撮影の依頼と、許可待ちの撮影の中止。
	#[cfg(feature = "camera")]
	pub capture: ruvo_platform::PendingCapture,
	/// 処理中に UIKit から再入しないよう、後で触覚を再生する。
	#[cfg(feature = "haptics")]
	pub impact: Option<ruvo_platform::Impact>,
	/// 描画面の上に重ねる表示。
	pub overlays: Option<OverlayList>,
	/// 開く警告、操作の一覧、メニュー。続けて届くので、すべて残す。
	pub dialogs: Vec<ruvo_platform::DialogRequest>,
	/// 答えを待たずに閉じる表示の番号。
	pub closed_dialogs: Vec<u32>,
	/// `Some(None)` は取り消し。
	pub wake: Option<Option<Time>>,
	/// `Some(None)` は、表示した文字の選択の終わり。
	pub selection: Option<Option<ruvo_platform::TextSelection>>,
	/// アプリが選んだ画面の設定。
	pub screen: Option<ruvo_platform::ScreenOptions>,
	/// `Some(None)` は入力の終了。
	pub text_input: Option<Option<TextInput>>,
	pub text_changed: bool,
	/// これから展開する、同梱画像のファイルの中身。
	pub encoded: Vec<Decode>,
	/// 展開した画像。
	pub images: ImageBatch,
	pub released: Vec<ImageId>,
	/// 更新に成功したか、表示するエラー。
	pub update: Option<Result<(), String>>,
}

/// iOS で Engine の依頼を受ける。
pub struct IosPlatform {
	/// 別のスレッドからの結果を受け取るまで、複数の画面更新にまたがって保持する。
	pub(super) decoding: Decoding,
	#[cfg(any(feature = "storage", feature = "files"))]
	storage: Option<ruvo_host_apple::FileStorage>,
	haptics: bool,
	started: Instant,
	#[cfg(feature = "widgets")]
	widgets: Option<ruvo_widgets_apple::Widgets>,
	requests: Rc<RefCell<Requests>>,
	#[cfg(feature = "media")]
	media: ruvo_media_apple::Players,
	#[cfg(feature = "development")]
	link: Option<Rc<DevLink>>,
}

impl IosPlatform {
	/// 依頼の置き場と、開発サーバーへの接続を受け取って作る。
	pub fn new(
		requests: Rc<RefCell<Requests>>,
		#[cfg(feature = "media")] media: ruvo_media_apple::Players,
		#[cfg(feature = "development")] link: Option<Rc<DevLink>>,
	) -> Self {
		#[cfg(feature = "haptics")]
		// SAFETY: iOS 15 以降のメインスレッドで機器の情報を問い合わせる。
		// 返されたオブジェクトはこの式の間保持し、真偽値だけを保存する。
		let haptics = !cfg!(target_abi = "sim")
			&& unsafe { CHHapticEngine::capabilitiesForHardware().supportsHaptics() };
		#[cfg(not(feature = "haptics"))]
		let haptics = false;

		let started = Instant::now();

		super::timing::origin(started);

		Self {
			started,
			decoding: Decoding::default(),
			haptics,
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

impl Platform for IosPlatform {
	ruvo_platform::impl_queued_requests!(requests, link);
	ruvo_platform::impl_stderr_log!(link);
	ruvo_host_apple::platform_requests!(requests);

	/// このアプリ用のストレージを返す。実際のファイルは初回の操作時に作る。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage(&mut self) -> Option<&mut dyn ruvo_platform::StorageBackend> {
		Some(self.storage.as_mut()?)
	}

	/// `ruvo dev ios` の名前を返す。
	fn name(&self) -> &str {
		"ios"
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

	/// 起動からの時間を返す。端末が眠っている間は進まない。
	fn now(&self) -> Time {
		self.started.elapsed().as_secs_f64() * 1000.0
	}

	/// 選んだ文字の両端を記録する。
	fn set_text_selection(&mut self, selection: Option<ruvo_platform::TextSelection>) {
		self.requests.borrow_mut().selection = Some(selection);
	}

	/// 入力欄の中も、同じつまみとメニューで選ぶ。
	fn edits_text_by_touch(&self) -> bool {
		true
	}

	/// 長押しで文字を選ぶ。つまみとメニューは selection.rs が出す。
	fn selects_text_by_touch(&self) -> bool {
		true
	}

	/// 変えられる画面の設定を返す。
	fn screen_support(&self) -> ruvo_platform::ScreenSupport {
		ruvo_platform::ScreenSupport {
			status_bar: true,
			orientation: true,
			keep_awake: true,
		}
	}

	/// 画面の設定を記録する。
	fn set_screen(&mut self, options: ruvo_platform::ScreenOptions) {
		self.requests.borrow_mut().screen = Some(options);
	}

	/// IME 以外が文字を変えたことを記録する。
	fn text_input_changed(&mut self) {
		self.requests.borrow_mut().text_changed = true;
	}

	/// クリップボードを読む。OS が利用者に許可を求めることがある。
	fn read_clipboard(&mut self) -> Option<String> {
		// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
		let text = unsafe { UIPasteboard::generalPasteboard().string() };

		text.map(|text| text.to_string())
	}

	#[cfg(feature = "notifications")]
	ruvo_notifications_apple::platform_notifications!(requests);

	/// 組み込んだ機能のうち、この端末とアプリの設定で使えるものを返す。
	#[cfg(feature = "services")]
	fn service_support(&self) -> ruvo_platform::ServiceSupport {
		ruvo_services_apple::service_support!()
	}

	#[cfg(feature = "services")]
	ruvo_services_apple::platform_services!(requests);

	/// 撮影画面か写真選択を開けるかを返す。許可は求めない。
	#[cfg(feature = "camera")]
	fn supports_camera(&self) -> bool {
		super::camera::source().is_some()
	}

	#[cfg(feature = "media")]
	ruvo_media_apple::platform_media!(media, background = false);

	/// OS の警告、操作の一覧、メニューのうち、使える種類を返す。
	fn dialog_support(&self) -> ruvo_platform::DialogSupport {
		super::dialog::supported()
	}

	/// UIKit の部品で見せられる種類を返す。
	fn controls(&self) -> Vec<ruvo_platform::ControlSupport> {
		objc2::MainThreadMarker::new().map_or_else(Vec::new, super::control::supported)
	}

	/// 動いている画面は、レイヤーに分けて受け取る。
	fn separates_moving(&self) -> bool {
		true
	}

	/// iOS 26 以降は、OS のガラス (UIGlassEffect) を使える。
	fn supports_glass(&self) -> bool {
		objc2::runtime::AnyClass::get(c"UIGlassEffect").is_some()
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

	/// 実機の機能を知らせる。シミュレーターでは触覚を提供しない。
	fn device_support(&self) -> ruvo_platform::DeviceSupport {
		ruvo_platform::DeviceSupport {
			clipboard_write: true,
			haptics: self.haptics,
		}
	}

	/// タッチの処理を終えてから、画面のビューを使って触覚を再生する。
	#[cfg(feature = "haptics")]
	fn impact(&mut self, style: ruvo_platform::Impact) -> Result<(), ruvo_platform::DeviceError> {
		if !self.haptics {
			return Err(ruvo_platform::DeviceError::Unavailable);
		}

		self.requests.borrow_mut().impact = Some(style);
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

	/// UIApplication に URL を渡す。開けたかの通知は受け取らない。
	fn open_url(&mut self, url: &str) -> Result<(), ruvo_platform::DeviceError> {
		use objc2::rc::Retained;
		use objc2::runtime::{AnyObject, Bool};
		use objc2::{class, msg_send};

		let text = NSString::from_str(url);

		// SAFETY: クラスと引数の型は Foundation と UIKit の宣言のとおりで、メインスレッドで呼ぶ。
		// 完了の通知は省略できる。
		unsafe {
			let target: Option<Retained<AnyObject>> =
				msg_send![class!(NSURL), URLWithString: &*text];
			let Some(target) = target else {
				return Err(ruvo_platform::DeviceError::Invalid);
			};
			let application: Retained<AnyObject> =
				msg_send![class!(UIApplication), sharedApplication];
			let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
			let done: Option<&block2::Block<dyn Fn(Bool)>> = None;
			let _: () = msg_send![
				&*application,
				openURL: &*target,
				options: &*options,
				completionHandler: done
			];
		}

		Ok(())
	}

	/// クリップボードに書く。UIKit は書き込みの成否を返さない。
	fn copy_text(&mut self, text: &str) -> Result<(), ruvo_platform::DeviceError> {
		let text = NSString::from_str(text);

		// SAFETY: メインスレッドで呼び、所有する文字列を呼び出し終了まで保持する。
		// クリップボードは文字列を複製する。
		unsafe { UIPasteboard::generalPasteboard().setString(Some(&text)) };
		Ok(())
	}

	/// アプリに含まれない画像を断る。
	fn load_image(&mut self, id: ImageId, source: &str) {
		let result = Err(msg!("image.use_import", source));

		self.requests.borrow_mut().images.push(id, result);
	}

	/// アプリに含まれる画像の展開を頼む。結果は後で Engine に届く。
	fn load_image_data(&mut self, id: ImageId, data: &[u8]) -> bool {
		if let Some(job) = self.decoding.request(id, data) {
			self.requests.borrow_mut().encoded.push(job);
		}

		true
	}

	/// 同梱画像の中身は Engine と共有し、同時に複数の画像を読むときも複製しない。
	fn load_image_asset(&mut self, id: ImageId, data: &ruvo_platform::AssetBytes) -> bool {
		if let Some(job) = self.decoding.request(id, data.clone()) {
			self.requests.borrow_mut().encoded.push(job);
		}

		true
	}

	/// SVG を描画命令に直す。
	#[cfg(feature = "svg")]
	fn read_svg(&mut self, data: &[u8]) -> Option<Result<ruvo_platform::VectorImage, String>> {
		Some(ruvo_svg::parse(data))
	}

	/// 解放する画像を記録する。
	fn release_image(&mut self, id: ImageId) {
		self.decoding.cancel(id);
		self.requests.borrow_mut().released.push(id);
	}
}
