//! 押されているキーを管理し、Engine に渡すイベントを作る。
//!
//! 主な機能
//! - 離したときに、押したときと同じ名前を返す
//! - 修飾キーの押下と解放の区別
//! - AppKit から届かない解放の補完

use ruvo_platform::{KeyEvent, Modifiers};

use crate::keys;

/// 仮想キーコードのうち、Caps Lock の番号。
const CAPS_LOCK: u16 = 57;

/// Engine に押したと伝え、まだ離したと伝えていないキー。
#[derive(Default)]
pub struct Keyboard {
	/// 仮想キーコードと、押したときの `key`。
	pressed: Vec<(u16, String)>,
}

impl Keyboard {
	/// 押したことを記録し、イベントを作る。
	pub fn press(
		&mut self,
		keycode: u16,
		characters: &str,
		repeat: bool,
		modifiers: Modifiers,
	) -> KeyEvent {
		let key = keys::key(keycode, characters);

		self.take(keycode);
		self.pressed.push((keycode, key.clone()));
		event(true, keycode, key, repeat, modifiers)
	}

	/// 離したイベントを作る。押したと伝えていないキーなら `None`。
	pub fn release(&mut self, keycode: u16, modifiers: Modifiers) -> Option<KeyEvent> {
		let key = self.take(keycode)?;

		Some(event(false, keycode, key, false, modifiers))
	}

	/// 修飾キーの変化をイベントにする。`modifiers` は変化した後の状態。
	///
	/// AppKit は、変化したキーと、左右を区別しない状態しか伝えない。そのため、既に押されて
	/// いるキーの変化は解放とみなす。
	pub fn change_modifier(&mut self, keycode: u16, modifiers: Modifiers) -> Vec<KeyEvent> {
		if keycode == CAPS_LOCK {
			let down = self.press(keycode, "", false, modifiers);

			return [Some(down), self.release(keycode, modifiers)]
				.into_iter()
				.flatten()
				.collect();
		}

		if !keys::is_modifier(keycode) {
			return Vec::new();
		}

		let held = match keycode {
			56 | 60 => modifiers.shift,
			59 | 62 => modifiers.ctrl,
			58 | 61 => modifiers.alt,
			_ => modifiers.meta,
		};
		let pressed = self.pressed.iter().any(|(code, _)| *code == keycode);

		if held && !pressed {
			return vec![self.press(keycode, "", false, modifiers)];
		}

		let mut events = Vec::new();

		// Command を押している間は、ほかのキーを離しても AppKit が keyUp を送らない。
		if matches!(keycode, 54 | 55) && !held {
			events = self.release_where(modifiers, |code| !keys::is_modifier(code));
		}

		events.extend(self.release(keycode, modifiers));
		events
	}

	/// 押されているキーをすべて離す。ウィンドウが入力を受けられなくなったときに使う。
	pub fn release_all(&mut self) -> Vec<KeyEvent> {
		self.release_where(Modifiers::default(), |_| true)
	}

	/// 条件に合うキーを離す。
	fn release_where(
		&mut self,
		modifiers: Modifiers,
		matches: impl Fn(u16) -> bool,
	) -> Vec<KeyEvent> {
		self.pressed
			.extract_if(.., |(code, _)| matches(*code))
			.map(|(code, key)| event(false, code, key, false, modifiers))
			.collect()
	}

	/// 記録から取り除き、押したときの `key` を返す。
	fn take(&mut self, keycode: u16) -> Option<String> {
		let index = self.pressed.iter().position(|(code, _)| *code == keycode)?;

		Some(self.pressed.remove(index).1)
	}
}

/// イベントを作る。
fn event(down: bool, keycode: u16, key: String, repeat: bool, modifiers: Modifiers) -> KeyEvent {
	KeyEvent {
		down,
		key,
		code: keys::code(keycode).to_owned(),
		repeat,
		modifiers,
	}
}
