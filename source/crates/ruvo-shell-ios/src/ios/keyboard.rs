//! 物理キーボードの入力を Engine のイベントへ直す。
//!
//! 主な機能
//! - UIPress から KeyEvent への変換
//! - 修飾キーの読み取り

use objc2::MainThreadMarker;
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIKeyModifierFlags, UIPress};
use ruvo_platform::{KeyEvent, Modifiers};
use ruvo_shell_ios::keys;

/// 押された、または離されたキーを取り出す。リモコンのボタンなどは除く。
///
/// iOS は押し続けたときに繰り返しを送らないので、`repeat` は常に false になる。
pub fn events(presses: &NSSet<UIPress>, down: bool, mtm: MainThreadMarker) -> Vec<KeyEvent> {
	let event = |press: objc2::rc::Retained<UIPress>| {
		let key = press.key(mtm)?;
		let usage = u16::try_from(key.keyCode().0).ok()?;

		Some(KeyEvent {
			down,
			key: keys::key(usage, &key.characters().to_string()),
			code: keys::code(usage),
			repeat: false,
			modifiers: modifiers(key.modifierFlags()),
		})
	};

	presses.iter().filter_map(event).collect()
}

/// 修飾キーの状態を直す。
pub fn modifiers(flags: UIKeyModifierFlags) -> Modifiers {
	Modifiers {
		shift: flags.contains(UIKeyModifierFlags::Shift),
		ctrl: flags.contains(UIKeyModifierFlags::Control),
		alt: flags.contains(UIKeyModifierFlags::Alternate),
		meta: flags.contains(UIKeyModifierFlags::Command),
	}
}
