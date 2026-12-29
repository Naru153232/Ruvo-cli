//! EngineがOSに頼む処理と、画面の状態を定義する。

use ruvo_protocol::EngineMessage;

use crate::{Insets, LogLevel, Rect, Scene};

/// 単調に増える時計の値。単位はミリ秒で、原点はホストが決める。
pub type Time = f64;

/// Engineが読み込んだ画像の番号。画素はホストが持つ。
pub type ImageId = u64;

/// 端より先へスクロールしたときの見せ方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OverscrollStyle {
	/// 端で止まる。
	#[default]
	None,
	/// 中身がずれ、離すと戻る。iOSとmacOSの動き。
	Bounce,
	/// 中身が伸び、離すと戻る。Androidの動き。
	Stretch,
}

/// スクロールの見せ方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollStyle {
	pub overscroll: OverscrollStyle,
	/// 動かしている間に、Engineがスクロールバーを描くか。
	pub bars: bool,
}

/// Engineがホストに頼む処理。Engineの処理中に呼ばれるので、ここからEngineを呼び返さない。
pub trait Platform {
	/// `ruvo dev <名前>` で使う名前を返す。例: `macos`、`ios`。
	fn name(&self) -> &str;

	/// 現在の時刻を返す。
	fn now(&self) -> Time;

	/// 次の画面更新で1回だけ描くよう頼む。重複した依頼はまとめてよい。
	fn request_frame(&mut self);

	/// `time` に [`Event::Wake`](crate::Event::Wake) を1回送るよう頼む。前の依頼は置き換える。
	/// `None` は取り消し。
	fn wake_at(&mut self, time: Option<Time>);

	/// 開発サーバーへ送る。接続がなければ捨てる。
	fn send(&mut self, message: EngineMessage);

	/// 開発者向けの記録を出す。
	fn log(&mut self, level: LogLevel, message: &str);

	/// マウスカーソルの形を変える。
	fn set_cursor(&mut self, _cursor: Cursor) {}

	/// 文字入力の開始、位置の変化、終了(`None`)を伝える。
	/// モバイルはキーボードを出し入れし、デスクトップはIMEの候補の位置を合わせる。
	fn set_text_input(&mut self, _input: Option<TextInput>) {}

	/// このOSでのスクロールの見せ方を返す。
	fn scroll_style(&self) -> ScrollStyle {
		ScrollStyle::default()
	}

	/// ホスト以外が編集中の文字や選択範囲を変えたことを伝える。
	fn text_input_changed(&mut self) {}

	/// 入力欄の外で選んだ文字の、両端の位置を伝える。スクロールで動いたときも呼び、選択が終わると
	/// `None` を渡す。モバイルはつまみとコピーのメニューを出すために使う。
	fn set_text_selection(&mut self, _selection: Option<TextSelection>) {}

	/// 入力欄の中の文字も、指の長押しで選ぶか。`true` なら [`Self::set_text_selection`] で両端を伝える。
	/// 何も選んでいないときは両端が同じ矩形になるので、つまみを出さず、貼り付けなどのメニューだけを出す。
	fn edits_text_by_touch(&self) -> bool {
		false
	}

	/// 指の長押しで文字を選ぶか。つまみとコピーのメニューを出せるホストだけが `true` を返す。
	fn selects_text_by_touch(&self) -> bool {
		false
	}

	/// このホストのアプリ専用ストレージ。利用できないホストでは None。
	fn storage(&mut self) -> Option<&mut dyn crate::StorageBackend> {
		None
	}

	/// SDK から要求できる端末操作。未対応のホストはすべて無効。
	fn device_support(&self) -> crate::DeviceSupport {
		crate::DeviceSupport::default()
	}

	/// アプリが変えられる画面の設定。
	fn screen_support(&self) -> crate::ScreenSupport {
		crate::ScreenSupport::default()
	}

	/// 画面の設定を丸ごと置き換える。対応しない項目は無視する。
	fn set_screen(&mut self, _options: crate::ScreenOptions) {}

	/// アプリがウィンドウの題名、大きさ、全画面を変えられるかを返す。
	fn supports_window(&self) -> bool {
		false
	}

	/// ウィンドウの設定を丸ごと置き換える。
	fn set_window(&mut self, _options: crate::WindowOptions) {}

	/// アプリがメニューバーにメニューを加えられるかを返す。
	fn supports_menu(&self) -> bool {
		false
	}

	/// アプリが加えるメニューを丸ごと置き換える。選ばれたら Engine の `select_menu` を呼ぶ。
	fn set_menu(&mut self, _menus: Vec<crate::Menu>) {}

	/// OS の警告、操作の一覧、メニューのうち、使える種類を返す。
	fn dialog_support(&self) -> crate::DialogSupport {
		crate::DialogSupport::default()
	}

	/// 使えると答えた種類の表示を開く。閉じたら、同じ番号を付けて Engine の `answer_dialog` を
	/// 一度だけ呼ぶ。Engine の処理が終わってから呼ぶこと。
	fn open_dialog(&mut self, _request: crate::DialogRequest) {}

	/// 開いた表示を、答えを待たずに閉じる。もう閉じていれば何もしない。
	fn close_dialog(&mut self, _id: u32) {}

	/// 利用者の言語を `ja-JP` の形で返す。分からなければ `None`。
	fn locale(&self) -> Option<String> {
		None
	}

	/// アプリが URL を OS の標準のアプリで開けるかを返す。
	fn supports_open_url(&self) -> bool {
		false
	}

	/// 検査済みの URL を OS に渡す。開いた先で表示できたかは分からない。
	fn open_url(&mut self, _url: &str) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 通信や機密情報の保存など、後から結果を返す機能への対応を返す。
	fn service_support(&self) -> crate::ServiceSupport {
		crate::ServiceSupport::default()
	}

	/// 検査済みの依頼を受け付ける。結果は Engine の処理が終わった後、UI スレッドで
	/// 同じ番号を付けて一度だけ返す。内容や失敗の詳細を記録に出さない。
	fn start_service(
		&mut self,
		_token: u64,
		_request: crate::ServiceRequest,
	) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 未完了の依頼を止める。既に OS が確定した変更は戻さなくてよい。
	fn cancel_service(&mut self, _token: u64) {}

	/// 画像の通信を止め、同時実行の枠を空けてよいときは true を返す。
	/// 通信が止められず、必ず後で完了を通知するホストだけ false を返す。
	fn cancel_image_download(&mut self, token: u64) -> bool {
		self.cancel_service(token);
		true
	}

	/// 再生できるものを返す。
	fn media_support(&self) -> crate::MediaSupport {
		crate::MediaSupport::default()
	}

	/// 検査済みの音声か動画を開き、準備を始める。開けたら、止まった状態で始まる。
	/// 変化は、Engine の処理が終わった後に UI スレッドで、同じ番号を付けて返す。
	fn open_media(
		&mut self,
		_id: u64,
		_kind: crate::MediaKind,
		_source: crate::MediaSource,
	) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 開いた再生に指示する。知らない番号は無視する。
	fn control_media(&mut self, _id: u64, _command: crate::MediaCommand) {}

	/// 描画面の上に重ねる表示を、一覧で置き換える。前と変わったときだけ、描画の後に呼ぶ。
	/// 一覧にない要素の表示は外す。Engine の処理中に呼ぶので、OS への反映は後でよい。
	fn set_overlays(&mut self, _overlays: &[crate::Overlay]) {}

	/// OS の部品で表示できる操作部品を返す。起動時に一度だけ尋ねる。載せないものは Engine が描く。
	fn controls(&self) -> Vec<crate::ControlSupport> {
		Vec::new()
	}

	/// [`crate::OverlayContent::Glass`] を OS のガラスで表示できるか。偽なら Engine がぼかして描く。
	fn supports_glass(&self) -> bool {
		false
	}

	/// 動いている画面を [`crate::Front`] に分けて受け取り、OS のレイヤーで重ねられるか。
	fn separates_moving(&self) -> bool {
		false
	}

	/// このホストが概算の位置を返す仕組みを持つか調べる。
	fn supports_location(&self) -> bool {
		false
	}

	/// 取得や許可画面の表示を行わず、現在の許可状態だけを返す。
	fn location_permission(&self) -> Result<crate::LocationPermission, crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 前面で一回だけ測位を依頼する。結果は UI スレッドへ後で返す。
	fn start_location(&mut self, _token: u64) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 未完了の測位を止め、該当する番号の結果を捨てる。
	fn cancel_location(&mut self, _token: u64) {}

	/// 標準の撮影操作を利用できるかを返す。この確認で撮影を開始しない。
	fn supports_camera(&self) -> bool {
		false
	}

	/// 撮影を依頼する。利用者の操作が済んだ後、同じ番号で一度だけ応答する。
	fn start_capture(&mut self, _token: u64) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 未完了の撮影結果を破棄する。既に開いた OS の画面は利用者が閉じる。
	fn cancel_capture(&mut self, _token: u64) {}

	/// 検査済みの画素を画像として受け取り、通常の画像と同じ経路で寸法を返す。
	fn load_camera_image(&mut self, _id: ImageId, _frame: &crate::CameraFrame) {}

	/// 通知を組み込んだホストかを返す。許可状態はアプリごとに別途照会する。
	fn supports_notifications(&self) -> bool {
		false
	}

	/// Engine を呼び返さずに操作を開始する。返答は OS のイベントループに戻ってから渡す。
	fn start_notification(
		&mut self,
		_request: crate::NotificationRequest,
	) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// まだ送っていない通知を取り消す。表示済みの許可画面は OS の判断に委ねる。
	fn cancel_notification(&mut self, _token: u64) {}

	/// ホーム画面などのウィジェットを含むアプリかを返す。
	fn supports_widgets(&self) -> bool {
		false
	}

	/// 計算済みの表示データを保存し、置かれているウィジェットの描き直しを OS に頼む。
	/// 設定にない名前は [`DeviceError::Invalid`](crate::DeviceError::Invalid) で断る。
	fn update_widget(&mut self, _name: &str, _content: &str) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 利用者の操作に応じてクリップボードに書き、OS が通知した失敗を返す。
	fn copy_text(&mut self, _text: &str) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// 短い触覚フィードバックを要求する。
	fn impact(&mut self, _style: crate::Impact) -> Result<(), crate::DeviceError> {
		Err(crate::DeviceError::Unavailable)
	}

	/// クリップボードの文字列を読む。
	fn read_clipboard(&mut self) -> Option<String> {
		None
	}

	/// 入力欄のコピーと切り取りに使う。
	fn write_clipboard(&mut self, text: &str) {
		let _ = self.copy_text(text);
	}

	/// 画像を読み込む。結果は、後から [`Event::ImageLoaded`](crate::Event::ImageLoaded) で返す。
	/// デコードした画素は、[`Self::release_image`] が呼ばれるまでホストが保持する。
	fn load_image(&mut self, _id: ImageId, _source: &str) {}

	/// アプリに含まれる画像ファイルの中身を渡す。結果の返し方は [`Self::load_image`] と同じ。
	/// 形式を読めないなど、後から結果を返せないときは `false` を返す。
	fn load_image_data(&mut self, _id: ImageId, _data: &[u8]) -> bool {
		false
	}

	/// 同梱画像を共有する。展開を保留しないホストはこれまで通りバイト列だけを借りる。
	fn load_image_asset(&mut self, id: ImageId, bytes: &crate::AssetBytes) -> bool {
		self.load_image_data(id, bytes)
	}

	/// SVG を描画命令に直す。`None` なら、[`Self::load_image_data`] に渡す。
	/// SVG を自分で描けるブラウザ以外のホストは、`ruvo-svg` を呼ぶ。
	fn read_svg(&mut self, _data: &[u8]) -> Option<Result<crate::VectorImage, String>> {
		None
	}

	/// 使わなくなった画像を解放する。
	fn release_image(&mut self, _id: ImageId) {}
}

/// [`Scene`] を1つの描画面に描く。
pub trait Renderer {
	/// 描画面の大きさを物理ピクセルで設定する。
	fn resize(&mut self, width: u32, height: u32);

	/// 描いて表示する。失敗したら、ホストは描画面を作り直して同じ `scene` を描く。
	fn render(&mut self, scene: &Scene) -> Result<(), RenderError>;

	/// 作り直せるキャッシュを捨てる。メモリ警告のときに呼ぶ。
	fn trim(&mut self) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError(pub String);

impl std::fmt::Display for RenderError {
	/// 理由をそのまま表示する。
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(&self.0)
	}
}

impl std::error::Error for RenderError {}

/// 画面に関する値。どれも実行中に変わりうるので、変わるたびに全体を渡す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
	pub width: f32,
	pub height: f32,
	/// 論理ピクセル1つあたりの物理ピクセル数。
	pub scale: f32,
	/// ノッチ、角、システムバーに隠れる幅。
	pub safe_area: Insets,
	/// 画面下のソフトウェアキーボードに隠れる高さ。
	pub keyboard_height: f32,
	pub color_scheme: ColorScheme,
	/// OSの「視差効果を減らす」設定。
	pub reduced_motion: bool,
	/// OSの文字サイズの設定。標準を1とする倍率で、Engineがすべての文字に掛ける。
	/// 正の有限の値でなければ1とみなす。
	pub font_scale: f32,
	/// OSの「コントラストを上げる」設定。CSSの `prefers-contrast: more` になる。
	pub high_contrast: bool,
	/// OSの「透明度を下げる」設定。CSSの `prefers-reduced-transparency: reduce` になる。
	pub reduced_transparency: bool,
	/// 主に指で操作するか。iOS と Android では、値によらず指とみなす。
	/// CSSの `hover: none` と `pointer: coarse` になる。
	pub touch: bool,
	/// 折りたたみ端末の折り目。なければ `None`。
	pub fold: Option<Fold>,
}

/// ウィンドウを横切る折り目かヒンジ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fold {
	/// ウィンドウの左上を原点とする位置。折り目に幅がなければ、幅か高さが 0 になる。
	pub bounds: Rect,
	/// 途中まで開いて止まっているか。偽なら平らに開いている。
	pub half_opened: bool,
	/// 折り目の両側を、別の領域として扱うべきか。
	pub separating: bool,
}

impl Viewport {
	/// 隠れる部分のない画面を作る。
	pub fn new(width: f32, height: f32, scale: f32) -> Self {
		Self {
			width,
			height,
			scale,
			safe_area: Insets::default(),
			keyboard_height: 0.0,
			color_scheme: ColorScheme::Light,
			reduced_motion: false,
			font_scale: 1.0,
			high_contrast: false,
			reduced_transparency: false,
			touch: false,
			fold: None,
		}
	}

	/// 横長かを返す。
	pub fn is_landscape(&self) -> bool {
		self.width > self.height
	}
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ColorScheme {
	#[default]
	Light,
	Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cursor {
	#[default]
	Default,
	Pointer,
	Text,
	Grab,
	Grabbing,
	NotAllowed,
	Move,
	Crosshair,
	Wait,
	ColResize,
	RowResize,
	None,
}

/// 編集中の入力欄。文字と選択範囲はEngineの `text_input_state` で読む。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextInput {
	/// キャレットの位置。ウィンドウの左上が原点。
	pub caret: Rect,
	pub kind: TextInputKind,
	/// 入力した文字を隠す欄か。
	pub secure: bool,
	/// 改行を入れられる欄か。
	pub multiline: bool,
	/// OS の入力の補助への希望。
	pub hints: crate::InputHints,
}

/// 入力欄の外で選んだ文字の両端。文字はEngineの `selected_text` で読む。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSelection {
	/// 先頭の文字の前に置いたキャレットの矩形。ウィンドウの左上が原点。
	pub start: Rect,
	/// 末尾の文字の後に置いたキャレットの矩形。
	pub end: Rect,
}

/// 適したソフトウェアキーボードの種類。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextInputKind {
	#[default]
	Text,
	Number,
	Email,
	Url,
	Phone,
	Search,
}
