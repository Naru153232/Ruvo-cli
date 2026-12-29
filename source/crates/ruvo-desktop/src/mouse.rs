//! 押しているマウスのボタンを管理する。

use ruvo_platform::PointerButton;

/// 押しているボタン。
///
/// マウスは1つの点なので、最初に押したボタンを離すまで、ほかのボタンは無視する。
#[derive(Default)]
pub struct Buttons {
	held: Option<PointerButton>,
}

impl Buttons {
	/// ボタンを押す。Engine に伝えるものなら `true`。
	pub fn press(&mut self, button: PointerButton) -> bool {
		if self.held.is_some() {
			return false;
		}

		self.held = Some(button);
		true
	}

	/// ボタンを離す。押したと伝えたものなら `true`。
	pub fn release(&mut self, button: PointerButton) -> bool {
		self.held.take_if(|held| *held == button).is_some()
	}

	/// 押している操作が OS に取られたときに、そのボタンを返して忘れる。
	pub fn cancel(&mut self) -> Option<PointerButton> {
		self.held.take()
	}

	/// ボタンを押しているかを返す。
	pub fn is_held(&self) -> bool {
		self.held.is_some()
	}

	/// 移動のイベントに付けるボタンを返す。
	pub fn current(&self) -> PointerButton {
		self.held.unwrap_or_default()
	}
}
