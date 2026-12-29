//! マウスの操作を、Engine に渡す形に直す。
//!
//! 主な機能
//! - 押しているボタンの管理
//! - ホイールとトラックパッドの移動量の変換

use ruvo_platform::PointerButton;

/// 行単位で届くホイールの、1行あたりのピクセル数。
const LINE: f64 = 16.0;

/// 押しているボタン。
///
/// マウスは1つの点なので、最初に押したボタンを離すまで、ほかのボタンは無視する。
#[derive(Default)]
pub struct Buttons {
	/// AppKit のボタン番号と、Engine に伝えたボタン。
	held: Option<(isize, PointerButton)>,
}

impl Buttons {
	/// ボタンを押す。Engine に伝えないものは `None`。
	///
	/// macOS では、Control を押しながらのクリックが右クリックになる。
	pub fn press(&mut self, number: isize, control: bool) -> Option<PointerButton> {
		if self.held.is_some() {
			return None;
		}

		let button = match number {
			0 if control => PointerButton::Secondary,
			0 => PointerButton::Primary,
			1 => PointerButton::Secondary,
			2 => PointerButton::Middle,
			_ => return None,
		};

		self.held = Some((number, button));
		Some(button)
	}

	/// ボタンを離す。押したと伝えたものなら、そのときのボタンを返す。
	pub fn release(&mut self, number: isize) -> Option<PointerButton> {
		self.held
			.take_if(|(held, _)| *held == number)
			.map(|(_, button)| button)
	}

	/// 離した通知が届かなくなったときに、押していたボタンを返して忘れる。
	pub fn cancel(&mut self) -> Option<PointerButton> {
		self.held.take().map(|(_, button)| button)
	}

	/// ボタンを押しているかを返す。
	pub fn is_held(&self) -> bool {
		self.held.is_some()
	}

	/// 移動のイベントに付けるボタンを返す。
	pub fn current(&self) -> PointerButton {
		self.held.map(|(_, button)| button).unwrap_or_default()
	}
}

/// スクロール量を、右と下が正のピクセル数にする。`precise` はピクセル単位で届いたかを表す。
pub fn wheel_delta(x: f64, y: f64, precise: bool) -> (f32, f32) {
	let unit = if precise { 1.0 } else { LINE };
	let convert = |delta: f64| {
		if delta == 0.0 {
			0.0
		} else {
			(-delta * unit) as f32
		}
	};

	(convert(x), convert(y))
}
