//! 押されているキーを管理し、Engine に渡すイベントを作る。
//!
//! 主な機能
//! - 離したときに、押したときと同じ名前を返す
//! - ウィンドウが入力を失ったときに、押されているキーをすべて離す

use ruvo_platform::{KeyEvent, Modifiers};

/// Engine に押したと伝え、まだ離したと伝えていないキー。
#[derive(Default)]
pub struct Keyboard {
	/// OS のキー番号と、押したときのイベント。
	pressed: Vec<(u32, KeyEvent)>,
}

impl Keyboard {
	/// 押したことを記録し、イベントを作る。`id` は OS がキーごとに付ける番号。
	pub fn press(
		&mut self,
		id: u32,
		key: String,
		code: &str,
		repeat: bool,
		modifiers: Modifiers,
	) -> KeyEvent {
		let event = KeyEvent {
			down: true,
			key,
			code: code.to_owned(),
			repeat,
			modifiers,
		};

		self.pressed.retain(|(pressed, _)| *pressed != id);
		self.pressed.push((id, event.clone()));
		event
	}

	/// 離したイベントを作る。押したと伝えていないキーなら `None`。
	pub fn release(&mut self, id: u32, modifiers: Modifiers) -> Option<KeyEvent> {
		let index = self
			.pressed
			.iter()
			.position(|(pressed, _)| *pressed == id)?;
		let (_, event) = self.pressed.remove(index);

		Some(released(event, modifiers))
	}

	/// 押されているキーをすべて離す。
	pub fn release_all(&mut self) -> Vec<KeyEvent> {
		self.pressed
			.drain(..)
			.map(|(_, event)| released(event, Modifiers::default()))
			.collect()
	}
}

/// 押したときのイベントを、離したイベントに直す。
fn released(event: KeyEvent, modifiers: Modifiers) -> KeyEvent {
	KeyEvent {
		down: false,
		repeat: false,
		modifiers,
		..event
	}
}
