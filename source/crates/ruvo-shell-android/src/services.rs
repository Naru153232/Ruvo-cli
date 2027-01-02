//! ホストの共通部分が、OS に頼む処理の境界を定義する。
//!
//! 主な機能
//! - 記録とクリップボード、画像の読み込み
//! - 描画面への表示
//!
//! Android では bridge.rs と window.rs が、テストでは記録するだけの代役が実装する。

use ruvo_platform::{LogLevel, RenderError};
use ruvo_render_cpu::Frame;

/// JNI で受け取る画像も共通の描画器と同じ配置で持つ。
pub use ruvo_render_cpu::DecodedImage as Image;

/// OS に頼む処理。Engine の処理中に呼ばれるので、ここから Engine を呼び返さない。
pub trait Services {
	/// 開発者向けの記録を出す。
	fn log(&self, level: LogLevel, message: &str);

	/// ActivityManager が示すヒープの目安（MiB）。取得できなければ 0。
	fn memory_class(&self) -> i32 {
		0
	}

	/// 同梱した `application.js` を読み直す。開発版と、読めないときは None。
	fn application_script(&self) -> Option<Vec<u8>> {
		None
	}

	/// アプリの内部ディレクトリを返す。テストや利用できないホストでは None。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage_directory(&self) -> Option<std::path::PathBuf> {
		None
	}

	/// クリップボードの文字列を読む。
	fn read_clipboard(&self) -> Option<String>;

	/// 端末が提供する操作を返す。
	fn device_support(&self) -> ruvo_platform::DeviceSupport {
		ruvo_platform::DeviceSupport::default()
	}

	/// 画面の設定を変える。OS への反映は、この呼び出しの後でよい。
	fn set_screen(&self, _options: ruvo_platform::ScreenOptions) {}

	/// 検査済みの URL を開くアプリを起動する。
	fn open_url(&self, _url: &str) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// クリップボードへ文字列を書く。
	fn write_clipboard(&self, text: &str) -> Result<(), ruvo_platform::DeviceError>;

	/// アプリごとの構成と端末が概算の位置に対応するかを返す。
	#[cfg(feature = "location")]
	fn supports_location(&self) -> bool {
		false
	}

	/// 位置取得を始めずに現在の許可を調べる。
	#[cfg(feature = "location")]
	fn location_permission(
		&self,
	) -> Result<ruvo_platform::LocationPermission, ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// 画面操作から一回分の位置取得を依頼する。
	#[cfg(feature = "location")]
	fn start_location(&self, _token: u64) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// 未完了の位置取得を停止する。
	#[cfg(feature = "location")]
	fn cancel_location(&self, _token: u64) {}

	/// 通信、機密情報、生体認証、共有のうち使えるものを返す。
	#[cfg(feature = "services")]
	fn service_support(&self) -> ruvo_platform::ServiceSupport {
		ruvo_platform::ServiceSupport::default()
	}

	/// 呼び出しが終わった後に、番号に対応する結果を UI スレッドに返す。`scope` は秘密の保存先。
	#[cfg(feature = "services")]
	fn start_service(
		&self,
		_token: u64,
		_request: ruvo_platform::ServiceRequest,
		_scope: &str,
	) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// まだ届いていない依頼を取り消す。
	#[cfg(feature = "services")]
	fn cancel_service(&self, _token: u64) {}

	/// OS の撮影画面を利用できるかを調べる。
	#[cfg(feature = "camera")]
	fn supports_camera(&self) -> bool {
		false
	}

	/// 呼び出しが終わった後に、番号に対応する結果を UI スレッドに返す。
	#[cfg(feature = "camera")]
	fn start_capture(&self, _token: u64) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// まだ届いていない撮影結果を取り消す。
	#[cfg(feature = "camera")]
	fn cancel_capture(&self, _token: u64) {}

	/// UI スレッド上で OS の確認を受け付けられるかを調べる。
	#[cfg(feature = "notifications")]
	fn supports_notifications(&self) -> bool {
		false
	}

	/// 表示処理を次の UI 処理まで待たせ、同じ Engine への再入を防ぐ。
	#[cfg(feature = "notifications")]
	fn start_notification(
		&self,
		_request: ruvo_platform::NotificationRequest,
	) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// まだ表示されていない依頼の中止を伝える。
	#[cfg(feature = "notifications")]
	fn cancel_notification(&self, _token: u64) {}

	/// 端末が提供する触覚を要求する。
	#[cfg(feature = "haptics")]
	fn impact(&self, _style: ruvo_platform::Impact) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// 再生を含む構成かを返す。
	#[cfg(feature = "media")]
	fn supports_media(&self) -> bool {
		false
	}

	/// 準備を始める。変化は、Engine の処理が終わってから UI スレッドで届く。
	#[cfg(feature = "media")]
	fn open_media(
		&self,
		_id: u64,
		_source: &ruvo_platform::MediaSource,
	) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// 開いた再生に指示する。
	#[cfg(feature = "media")]
	fn control_media(&self, _id: u64, _command: ruvo_platform::MediaCommand) {}

	/// 描画面の上に重ねる表示を置き換える。並びは `Overlay::encode` で、論理ピクセル。
	#[cfg(feature = "video")]
	fn set_overlays(&self, _values: &[f64]) {}

	/// アプリの UI 部品の一覧を置き換える。
	#[cfg(feature = "native")]
	fn set_native_views(&self, _json: &str) {}

	/// OS の部品の標準の大きさを、JSON の数の並びで返す。
	fn control_sizes(&self) -> Option<String> {
		None
	}

	/// OS の部品の一覧を置き換える。
	fn set_controls(&self, _json: &str) {}

	/// 警告かメニューを開く。
	fn open_dialog(&self, _json: &str) {}

	/// 開いた警告かメニューを閉じる。
	fn close_dialog(&self, _id: u32) {}

	/// 端末にウィジェットを置けるかを調べる。
	#[cfg(feature = "widgets")]
	fn supports_widgets(&self) -> bool {
		false
	}

	/// 表示データを保存し、置かれているウィジェットを描き直す。
	#[cfg(feature = "widgets")]
	fn update_widget(&self, _name: &str, _content: &str) -> Result<(), ruvo_platform::DeviceError> {
		Err(ruvo_platform::DeviceError::Unavailable)
	}

	/// 画像ファイルの中身を読む。OS が読めない形式なら `None`。
	fn decode_image(&self, data: &[u8]) -> Option<Image>;

	/// 見せる大きさが変わった画像を、長い辺が `max` 画素に収まるように読み直す。
	fn decode_image_within(&self, data: &[u8], _max: u16) -> Option<Image> {
		self.decode_image(data)
	}
}

/// OS が用意した描画面。破棄すると OS に返す。
pub trait Surface {
	/// 乗算済みの RGBA8 の画素を表示する。失敗した描画面はもう使えない。
	fn present(&mut self, frame: Frame<'_>) -> Result<(), RenderError>;
}
