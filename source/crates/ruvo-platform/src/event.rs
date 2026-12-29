//! ホストがEngineに渡すイベント。位置はウィンドウの左上を原点とする論理ピクセルで表す。

use crate::{ImageId, Size, Viewport};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
	/// 大きさ、倍率、向き、セーフエリア、キーボード、配色のどれかが変わった。
	Viewport(Viewport),
	Pointer(PointerEvent),
	Wheel(WheelEvent),
	/// トラックパッドの操作の区切り。分からない装置では送らない。
	WheelPhase(WheelPhase),
	/// トラックパッドの拡大と回転。2本の指の操作は、Engineが指の動きから計算する。
	Gesture(GestureEvent),
	Key(KeyEvent),
	/// ウィンドウがキーボード入力を受けられるようになった、または失った。
	WindowFocus(bool),
	Lifecycle(Lifecycle),
	/// OSのメモリが足りない。Engineは作り直せるものを捨てる。
	MemoryWarning,
	/// 頼んだ時刻になった、またはJSがEngineの外で動いて結果を残した。
	Wake,
	/// 画像の読み込みが終わった。成功なら画素数を、失敗なら理由を渡す。
	ImageLoaded {
		id: ImageId,
		result: Result<Size, String>,
	},
}

/// アプリの状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle {
	/// 前面で操作できる。
	Active,
	/// 見えているが操作できない(通知センターなど)。描画は続ける。
	Inactive,
	/// 見えていない。タイマーとアニメーションを止める。
	Background,
}

/// マウス、指、ペンの1点。同時に触れた複数の点は `id` で区別する。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerEvent {
	pub id: u64,
	pub kind: PointerKind,
	pub phase: PointerPhase,
	pub x: f32,
	pub y: f32,
	/// 押した、または離したボタン。指は常に [`PointerButton::Primary`]。
	pub button: PointerButton,
	pub modifiers: Modifiers,
	/// ペンの筆圧と傾き。ほかの装置では0にする。
	pub pen: PenInput,
}

/// ペンの筆圧と傾き。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PenInput {
	/// 0から1まで。
	pub pressure: f32,
	/// 画面に垂直な状態からの傾き。-90度から90度までで、右へ倒すと正になる。
	pub tilt_x: f32,
	/// 手前へ倒すと正になる。
	pub tilt_y: f32,
}

impl PenInput {
	/// 画面からの高さの角度と、右を0として時計回りに測った向きから作る。角度はラジアン。
	pub fn from_angles(pressure: f32, altitude: f32, azimuth: f32) -> Self {
		let (height, flat) = altitude.sin_cos();
		let tilt = |part: f32| (part * flat).atan2(height).to_degrees();

		Self {
			pressure: pressure.clamp(0.0, 1.0),
			tilt_x: tilt(azimuth.cos()),
			tilt_y: tilt(azimuth.sin()),
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
	Mouse,
	Touch,
	Pen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerPhase {
	Down,
	Move,
	Up,
	/// システムのジェスチャーなどに取られた。
	Cancel,
	/// マウスがウィンドウの外へ出た。
	Leave,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PointerButton {
	#[default]
	Primary,
	Middle,
	Secondary,
}

/// ホイールまたはトラックパッド。正の値は右と下へのスクロール。
/// 慣性はOSが付けたものをそのまま渡す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelEvent {
	pub x: f32,
	pub y: f32,
	pub delta_x: f32,
	pub delta_y: f32,
}

/// トラックパッドでのスクロールの区切り。端より先へ引く表示に使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelPhase {
	/// 指で動かし始めた。
	Began,
	/// 指を離した。この後にOSの慣性が続くことがある。
	Released,
	/// 慣性も終わった。
	Ended,
}

/// トラックパッドの拡大と回転の1回の変化。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureEvent {
	pub phase: GesturePhase,
	pub x: f32,
	pub y: f32,
	/// 前の通知からの倍率。変わらなければ1。
	pub scale: f32,
	/// 前の通知からの角度。時計回りの度。
	pub rotation: f32,
}

/// 拡大と回転の区切り。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GesturePhase {
	Began,
	Changed,
	Ended,
}

/// 物理キー。文字の入力はIMEを通るので、Engineの `insert_text` などで別に渡す。
#[derive(Debug, Clone, PartialEq)]
pub struct KeyEvent {
	pub down: bool,
	/// DOMの `KeyboardEvent.key` と同じ値。例: `a`、`ArrowLeft`。
	pub key: String,
	/// DOMの `KeyboardEvent.code` と同じ値。例: `KeyA`。
	pub code: String,
	pub repeat: bool,
	pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
	pub shift: bool,
	pub ctrl: bool,
	pub alt: bool,
	/// AppleのCommandキー、WindowsのWindowsキー。
	pub meta: bool,
}

impl Modifiers {
	/// コピーなどのショートカットに使うキーが押されているかを返す。
	pub fn shortcut(&self) -> bool {
		self.ctrl || self.meta
	}
}
