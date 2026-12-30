//! Engine からの依頼を受け取る。
//!
//! 主な機能
//! - 依頼をためる。OS への反映は、Engine の処理が終わってから各ホストが行う
//! - 時計、記録、保存先、開発サーバーへの送信
//!
//! OS は、ウィンドウの操作の途中でもメッセージを届けることがある。Engine の処理中に OS を動かすと
//! Engine を二重に借用してしまうため、値を返す必要のある操作だけをその場で行う。

use ruvo_platform::msg;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_platform::{
	ControlSupport, Cursor, DeviceError, DeviceSupport, DialogRequest, DialogSupport, ImageId,
	LogLevel, NativeCall, Platform, ScrollStyle, ServiceRequest, ServiceSupport, TextInput, Time,
};
use ruvo_protocol::EngineMessage;
use ruvo_render_cpu::ImageBatch;

use crate::picture::Picture;

/// OS ごとに違う操作のうち、その場で結果を返すもの。Engine を呼び返してはならない。
pub trait Os {
	/// `ruvo dev <名前>` で使う名前を返す。
	fn name(&self) -> &'static str;

	/// アプリのデータを置く、利用者ごとのディレクトリを返す。
	fn data_directory(&self) -> Option<PathBuf>;

	/// 利用者の言語を `ja-JP` の形で返す。漢字だけの文の字形を選ぶのに使う。
	fn language(&self) -> Option<String> {
		None
	}

	/// クリップボードの文字を読む。
	fn read_clipboard(&mut self) -> Option<String>;

	/// 検査済みの URL を OS の標準のアプリで開く。
	fn open_url(&mut self, url: &str) -> Result<(), DeviceError>;

	/// クリップボードに文字を書く。
	fn write_clipboard(&mut self, text: &str) -> Result<(), DeviceError>;

	/// 画像を展開する。読めない形式なら `None`。
	fn decode(&mut self, data: &[u8]) -> Option<Picture>;

	/// この OS だけの機能の名前。呼び出しは [`Requests::native`] にためる。
	fn native_modules(&self) -> &'static [&'static str] {
		&[]
	}

	/// OS の部品で表示できる操作部品。載せないものは Engine が描く。
	fn controls(&self) -> Vec<ControlSupport> {
		Vec::new()
	}

	/// OS の警告、操作の一覧、メニュー、日付と時刻の選択のうち、使える種類。
	fn dialog_support(&self) -> DialogSupport {
		DialogSupport::default()
	}

	/// 音声と動画の再生。対応しないホストでは `None`。
	#[cfg(feature = "media")]
	fn players(&self) -> Option<&dyn crate::Players> {
		None
	}

	/// バックグラウンド処理の条件の調べ方。
	#[cfg(feature = "native")]
	fn conditions(&self) -> crate::Conditions;
}

/// OS の表示の開け閉め。
pub enum DialogOp {
	Open(DialogRequest),
	/// 答えを待たずに閉じる表示の番号。
	Close(u32),
}

/// Engine が処理中に出した依頼。同じ種類の依頼は最後のものだけを残す。
#[derive(Default)]
pub struct Requests {
	pub frame: bool,
	/// `Some(None)` は取り消し。
	pub wake: Option<Option<Time>>,
	/// `Some(None)` は入力の終了。
	pub text_input: Option<Option<TextInput>>,
	pub cursor: Option<Cursor>,
	/// 更新を反映できたか、できなかった理由。
	pub update: Option<Result<(), String>>,
	/// 読み込みを頼まれた画像と、その結果。
	pub(crate) images: ImageBatch,
	/// 使わなくなった画像。
	pub(crate) released: Vec<ImageId>,
	/// OS 固有の機能への呼び出しと、結果を返すときの番号。ホストが処理する。
	pub native: Vec<(u64, NativeCall)>,
	/// OS の表示を開くか閉じる依頼。頼まれた順に並ぶ。
	pub dialogs: Vec<DialogOp>,
	/// 描画面の上に重ねる表示の一覧。変わったときだけ入る。
	pub overlays: Option<Vec<ruvo_platform::Overlay>>,
}

/// デスクトップで Engine の依頼を受ける。
pub struct DesktopPlatform {
	os: Box<dyn Os>,
	started: Instant,
	requests: Rc<RefCell<Requests>>,
	#[cfg(any(feature = "storage", feature = "files"))]
	storage: Option<ruvo_storage::FileStorage>,
	#[cfg(feature = "development")]
	link: Option<Rc<DevLink>>,
}

impl DesktopPlatform {
	/// 開発版の受け口を作る。保存先は、CLI が渡すプロジェクトごとの領域にする。
	#[cfg(feature = "development")]
	pub(crate) fn new(
		os: Box<dyn Os>,
		requests: Rc<RefCell<Requests>>,
		link: Option<Rc<DevLink>>,
	) -> Self {
		let scope = std::env::var(ruvo_protocol::STORAGE_SCOPE_ENV).ok();
		let storage = os
			.data_directory()
			.zip(scope)
			.and_then(|(base, scope)| ruvo_storage::FileStorage::for_project(base, &scope));

		crate::background::set_conditions(os.conditions());

		Self {
			os,
			started: Instant::now(),
			requests,
			storage,
			link,
		}
	}

	/// 配布版の受け口を作る。保存先はアプリの識別子で分ける。
	#[cfg(not(feature = "development"))]
	pub(crate) fn new(os: Box<dyn Os>, requests: Rc<RefCell<Requests>>, _identifier: &str) -> Self {
		#[cfg(any(feature = "storage", feature = "files"))]
		let storage = os
			.data_directory()
			.and_then(|base| ruvo_storage::FileStorage::new(base, &format!("app-{_identifier}")));

		#[cfg(feature = "native")]
		crate::background::set_conditions(os.conditions());

		Self {
			os,
			started: Instant::now(),
			requests,
			#[cfg(any(feature = "storage", feature = "files"))]
			storage,
		}
	}
}

impl Platform for DesktopPlatform {
	/// このアプリ用のストレージを返す。実際のファイルは初回の操作時に作る。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage(&mut self) -> Option<&mut dyn ruvo_platform::StorageBackend> {
		Some(self.storage.as_mut()?)
	}

	/// OS の名前を返す。
	fn name(&self) -> &str {
		self.os.name()
	}

	/// 端で止め、動かしている間だけスクロールバーを出す。
	fn scroll_style(&self) -> ScrollStyle {
		ScrollStyle {
			bars: true,
			..ScrollStyle::default()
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

	/// OS 固有の機能だけに対応する。
	fn service_support(&self) -> ServiceSupport {
		let own = self.os.native_modules();

		ServiceSupport {
			network: cfg!(feature = "network"),
			picker: cfg!(feature = "picker"),
			websocket: cfg!(feature = "websocket"),
			#[cfg(feature = "native")]
			native: crate::native::modules(own),
			#[cfg(not(feature = "native"))]
			native: own,
			..ServiceSupport::default()
		}
	}

	/// OS の部品で表示できる種類を返す。
	fn controls(&self) -> Vec<ControlSupport> {
		self.os.controls()
	}

	/// OS の表示を使える種類を返す。
	fn dialog_support(&self) -> DialogSupport {
		self.os.dialog_support()
	}

	/// 開くのは、Engine の処理が終わってからにする。
	fn open_dialog(&mut self, request: DialogRequest) {
		self.requests
			.borrow_mut()
			.dialogs
			.push(DialogOp::Open(request));
	}

	/// 閉じるのも、開く依頼と同じ順に並べる。
	fn close_dialog(&mut self, id: u32) {
		self.requests.borrow_mut().dialogs.push(DialogOp::Close(id));
	}

	/// ホストが Engine の処理の後で反映する。
	fn set_overlays(&mut self, overlays: &[ruvo_platform::Overlay]) {
		self.requests.borrow_mut().overlays = Some(overlays.to_vec());
	}

	/// 組み込んだ機能のうち、この環境で再生できるものを返す。
	#[cfg(feature = "media")]
	fn media_support(&self) -> ruvo_platform::MediaSupport {
		let support = self
			.os
			.players()
			.map(crate::Players::support)
			.unwrap_or_default();

		ruvo_platform::MediaSupport {
			audio: support.audio && cfg!(feature = "audio"),
			video: support.video && cfg!(feature = "video"),
			..support
		}
	}

	/// 開いて準備を始める。
	#[cfg(feature = "media")]
	fn open_media(
		&mut self,
		id: u64,
		kind: ruvo_platform::MediaKind,
		source: ruvo_platform::MediaSource,
	) -> Result<(), DeviceError> {
		self.os
			.players()
			.ok_or(DeviceError::Unavailable)?
			.open(id, kind, source)
	}

	/// 開いた再生に指示する。
	#[cfg(feature = "media")]
	fn control_media(&mut self, id: u64, command: ruvo_platform::MediaCommand) {
		if let Some(players) = self.os.players() {
			players.control(id, command);
		}
	}

	/// 呼び出しをためる。Engine の処理が終わってから、ホストが実行して結果を返す。
	fn start_service(&mut self, token: u64, request: ServiceRequest) -> Result<(), DeviceError> {
		let call = match request {
			ServiceRequest::Native(call) => call,
			#[cfg(feature = "network")]
			ServiceRequest::Http(request) => return crate::network::start(token, request),
			#[cfg(feature = "websocket")]
			ServiceRequest::Socket(op) => {
				return ruvo_websocket::start(token, op, move |reply| {
					crate::native::deliver(crate::native::Outcome::Reply(token, reply));
				});
			}
			#[cfg(feature = "picker")]
			request @ (ServiceRequest::PickFile(_) | ServiceRequest::ExportFile { .. }) => {
				return crate::picker::start(token, request);
			}
			_ => return Err(DeviceError::Unavailable),
		};

		// 画面のスレッドを使わないものは、すぐに始める。結果は Host が受け取る。
		#[cfg(feature = "native")]
		if crate::native::owns(&call) {
			crate::native::start(token, call);
			return Ok(());
		}

		self.requests.borrow_mut().native.push((token, call));
		Ok(())
	}

	/// 画像の通信スレッドは途中で止められない。結果を返すまで同時実行の枠を使う。
	#[cfg(feature = "network")]
	fn cancel_image_download(&mut self, _token: u64) -> bool {
		false
	}

	/// まだ渡していない呼び出しは取り消す。
	fn cancel_service(&mut self, token: u64) {
		#[cfg(feature = "websocket")]
		ruvo_websocket::cancel(token);

		self.requests
			.borrow_mut()
			.native
			.retain(|(other, _)| *other != token);
	}

	/// 端末の通知を出せる。
	#[cfg(feature = "notifications")]
	fn supports_notifications(&self) -> bool {
		true
	}

	/// 通知の操作を始める。結果は Host が受け取る。
	#[cfg(feature = "notifications")]
	fn start_notification(
		&mut self,
		request: ruvo_platform::NotificationRequest,
	) -> Result<(), DeviceError> {
		crate::notifications::start(request)
	}

	/// 文字のコピーだけに対応する。
	fn device_support(&self) -> DeviceSupport {
		DeviceSupport {
			clipboard_write: true,
			haptics: false,
		}
	}

	/// OS が知らせる利用者の言語を返す。
	fn locale(&self) -> Option<String> {
		self.os.language()
	}

	/// OS の標準のアプリで URL を開ける。
	fn supports_open_url(&self) -> bool {
		true
	}

	/// URL を開く操作を OS に任せる。
	fn open_url(&mut self, url: &str) -> Result<(), DeviceError> {
		self.os.open_url(url)
	}

	/// クリップボードを読む。
	fn read_clipboard(&mut self) -> Option<String> {
		self.os.read_clipboard()
	}

	/// クリップボードに書く。OS が受理しなければ成功にしない。
	fn copy_text(&mut self, text: &str) -> Result<(), DeviceError> {
		self.os.write_clipboard(text)
	}

	/// `import` していない画像は、まだ読み込めないことを返す。
	fn load_image(&mut self, id: ImageId, _source: &str) {
		let reason = msg!("image.only_import", self.os.name());

		self.requests.borrow_mut().images.push(id, Err(reason));
	}

	/// アプリに含まれる画像を展開する。結果は、Engine の処理が終わってから返す。
	fn load_image_data(&mut self, id: ImageId, data: &[u8]) -> bool {
		self.requests
			.borrow_mut()
			.images
			.decode(id, data, |bytes| self.os.decode(bytes).map(Into::into))
	}

	/// 同梱素材は Engine と参照を共有し、展開を待つ間もファイル全体を複製しない。
	fn load_image_asset(&mut self, id: ImageId, data: &ruvo_platform::AssetBytes) -> bool {
		self.requests
			.borrow_mut()
			.images
			.decode(id, data.clone(), |bytes| {
				self.os.decode(bytes).map(Into::into)
			})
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

#[cfg(test)]
mod tests;
