//! Engine がブラウザに頼む処理。

use std::collections::HashMap;

use ruvo_platform::{
	AssetBytes, Cursor, DeviceError, DeviceSupport, ImageId, Impact, LogLevel, OverscrollStyle,
	Platform, ScreenOptions, ScreenOrientation, ScreenSupport, ScrollStyle, TextInput,
	TextSelection, Time,
};
use ruvo_protocol::EngineMessage;

use super::ffi;

/// 使える機能を表すビット。並びは `web/device.js` と一致させること。
const HAPTICS: u32 = 1;
const ORIENTATION: u32 = 2;
const KEEP_AWAKE: u32 = 4;

/// ブラウザのページを1つのアプリとして扱う。
#[derive(Default)]
pub struct BrowserPlatform {
	/// 利用中の同梱画像。最後の解放まで、素材の世代を識別する番地の再利用を防ぐ。
	image_assets: HashMap<ImageId, AssetBytes>,
	pub text_input: Option<TextInput>,
	/// 入力欄の状態がブラウザ側とずれている可能性がある。
	///
	/// 要素のフォーカスを変えるとイベントが同期で届くので、Engine の処理中には反映せず、
	/// 処理が終わってから [`App`](super::app::App) が反映する。
	pub is_text_input_stale: bool,
	/// まだブラウザに伝えていない、入力欄の外の選択範囲。内側の `None` は選択の終わり。
	pub text_selection: Option<Option<TextSelection>>,
}

impl Platform for BrowserPlatform {
	/// `ruvo dev web` の名前を返す。
	fn name(&self) -> &str {
		"web"
	}

	/// 端で止め、動かしている間だけスクロールバーを出す。
	fn scroll_style(&self) -> ScrollStyle {
		ScrollStyle {
			overscroll: OverscrollStyle::None,
			bars: true,
		}
	}

	/// `performance.now()` を返す。
	fn now(&self) -> Time {
		ffi::now()
	}

	/// 重複した依頼はブラウザ側でまとめる。
	fn request_frame(&mut self) {
		ffi::request_frame();
	}

	/// タイマーを1つだけ使う。
	fn wake_at(&mut self, time: Option<Time>) {
		ffi::wake_after(time.map_or(-1.0, |time| (time - ffi::now()).max(0.0)));
	}

	/// 送るとともに、エラーは画面にも出し、更新が成功したら消す。
	fn send(&mut self, message: EngineMessage) {
		match &message {
			EngineMessage::Applied { .. } => ffi::diagnostic(""),
			EngineMessage::Error(error) => ffi::diagnostic(&error.describe()),
			_ => {}
		}

		#[cfg(not(feature = "packaged"))]
		ffi::send(&message.to_json());
	}

	/// ブラウザのコンソールに書く。
	fn log(&mut self, level: LogLevel, message: &str) {
		let level = match level {
			LogLevel::Debug => 0,
			LogLevel::Info => 1,
			LogLevel::Warn => 2,
			LogLevel::Error => 3,
		};

		ffi::log(level, message);
	}

	/// CSS のカーソルに直す。
	fn set_cursor(&mut self, cursor: Cursor) {
		ffi::set_cursor(match cursor {
			Cursor::Default => "default",
			Cursor::Pointer => "pointer",
			Cursor::Text => "text",
			Cursor::Grab => "grab",
			Cursor::Grabbing => "grabbing",
			Cursor::NotAllowed => "not-allowed",
			Cursor::Move => "move",
			Cursor::Crosshair => "crosshair",
			Cursor::Wait => "wait",
			Cursor::ColResize => "col-resize",
			Cursor::RowResize => "row-resize",
			Cursor::None => "none",
		});
	}

	/// 後で反映するために覚える。
	fn set_text_input(&mut self, input: Option<TextInput>) {
		self.text_input = input;
		self.is_text_input_stale = true;
	}

	/// 後で反映するために覚える。
	fn text_input_changed(&mut self) {
		self.is_text_input_stale = true;
	}

	/// 入力欄と同じく、処理が終わってから反映するために覚える。
	fn set_text_selection(&mut self, selection: Option<TextSelection>) {
		self.text_selection = Some(selection);
	}

	/// つまみとコピーのメニューを `web/selection-handles.js` が出す。
	fn selects_text_by_touch(&self) -> bool {
		true
	}

	/// 組み込んだ再生機能を返す。隠れたタブでも、ブラウザは音声の再生を続ける。
	#[cfg(any(feature = "media", not(feature = "packaged")))]
	fn media_support(&self) -> ruvo_platform::MediaSupport {
		ruvo_platform::MediaSupport {
			audio: cfg!(any(feature = "audio", not(feature = "packaged"))),
			video: cfg!(any(feature = "video", not(feature = "packaged"))),
			background: true,
		}
	}

	/// 読み込みを始める。失敗は後から届く。
	#[cfg(any(feature = "media", not(feature = "packaged")))]
	fn open_media(
		&mut self,
		id: u64,
		kind: ruvo_platform::MediaKind,
		source: ruvo_platform::MediaSource,
	) -> Result<(), DeviceError> {
		super::media::open(id, kind, &source);
		Ok(())
	}

	/// 開いた再生に指示する。変化のイベントは、この呼び出しが終わってから届く。
	#[cfg(any(feature = "media", not(feature = "packaged")))]
	fn control_media(&mut self, id: u64, command: ruvo_platform::MediaCommand) {
		super::media::control(id, command);
	}

	/// 描画面の上に、動画とアプリのカスタム要素を重ねる。
	fn set_overlays(&mut self, overlays: &[ruvo_platform::Overlay]) {
		#[cfg(any(feature = "video", not(feature = "packaged")))]
		super::media::set_overlays(overlays);
		super::elements::set_overlays(overlays);
	}

	/// 振動の対応だけを答える。コピーは SDK がブラウザに直接頼む。
	fn device_support(&self) -> DeviceSupport {
		DeviceSupport {
			haptics: ffi::device_support() & HAPTICS != 0,
			..DeviceSupport::default()
		}
	}

	/// 短く振動させる。利用者がまだ操作していないページでは、ブラウザが断る。
	fn impact(&mut self, style: Impact) -> Result<(), DeviceError> {
		let style = match style {
			Impact::Light => 0,
			Impact::Medium => 1,
			Impact::Heavy => 2,
			Impact::Selection => 3,
			Impact::Success => 4,
			Impact::Warning => 5,
			Impact::Error => 6,
		};

		if ffi::impact(style) {
			Ok(())
		} else {
			Err(DeviceError::Denied)
		}
	}

	/// ブラウザにはステータスバーを変える機能がない。
	fn screen_support(&self) -> ScreenSupport {
		let support = ffi::device_support();

		ScreenSupport {
			status_bar: false,
			orientation: support & ORIENTATION != 0,
			keep_awake: support & KEEP_AWAKE != 0,
		}
	}

	/// 向きと自動消灯だけを変える。
	fn set_screen(&mut self, options: ScreenOptions) {
		let orientation = match options.orientation {
			ScreenOrientation::Auto => 0,
			ScreenOrientation::Portrait => 1,
			ScreenOrientation::Landscape => 2,
		};

		ffi::set_screen(orientation, options.keep_awake);
	}

	/// 非同期で書く。利用者の操作の処理中でないと、ブラウザが拒むことがある。
	fn write_clipboard(&mut self, text: &str) {
		ffi::write_clipboard(text);
	}

	/// 読み込みを始める。
	fn load_image(&mut self, id: ImageId, source: &str) {
		ffi::load_image(id, source);
	}

	/// 形式はブラウザが見分ける。読めないときも、結果は後から届く。
	fn load_image_data(&mut self, id: ImageId, data: &[u8]) -> bool {
		ffi::load_image_data(id, data, false);
		true
	}

	/// 同じ世代の画像は、元の領域の先頭をキーとしてブラウザで展開結果を共有する。
	fn load_image_asset(&mut self, id: ImageId, data: &AssetBytes) -> bool {
		self.image_assets.insert(id, data.clone());
		ffi::load_image_data(id, data, true);
		true
	}

	/// 画像を手放す。
	fn release_image(&mut self, id: ImageId) {
		ffi::release_image(id);
		self.image_assets.remove(&id);
	}
}
