//! 物理キーと IME のキーを、Web と同じ名前へ直す。
//!
//! 主な機能
//! - Android のキー番号から `KeyboardEvent.code` と `key` への変換
//! - 修飾キーの読み取りと、編集の命令への対応
//! - 改行キーのイベントの作成
//!
//! 番号と修飾キーの値は android.view.KeyEvent の公開定数で、変更されない。

use ruvo_engine::{EditCommand, Motion};
use ruvo_platform::{KeyEvent, Modifiers};

const META_SHIFT: i32 = 0x1;
const META_ALT: i32 = 0x2;
const META_CTRL: i32 = 0x1000;
const META_META: i32 = 0x1_0000;

/// 連続していないキーの番号と code。
const NAMED: &[(i32, &str)] = &[
	(19, "ArrowUp"),
	(20, "ArrowDown"),
	(21, "ArrowLeft"),
	(22, "ArrowRight"),
	(23, "Enter"),
	(55, "Comma"),
	(56, "Period"),
	(57, "AltLeft"),
	(58, "AltRight"),
	(59, "ShiftLeft"),
	(60, "ShiftRight"),
	(61, "Tab"),
	(62, "Space"),
	(66, "Enter"),
	(67, "Backspace"),
	(68, "Backquote"),
	(69, "Minus"),
	(70, "Equal"),
	(71, "BracketLeft"),
	(72, "BracketRight"),
	(73, "Backslash"),
	(74, "Semicolon"),
	(75, "Quote"),
	(76, "Slash"),
	(92, "PageUp"),
	(93, "PageDown"),
	(111, "Escape"),
	(112, "Delete"),
	(113, "ControlLeft"),
	(114, "ControlRight"),
	(115, "CapsLock"),
	(117, "MetaLeft"),
	(118, "MetaRight"),
	(122, "Home"),
	(123, "End"),
	(124, "Insert"),
	(143, "NumLock"),
	(154, "NumpadDivide"),
	(155, "NumpadMultiply"),
	(156, "NumpadSubtract"),
	(157, "NumpadAdd"),
	(158, "NumpadDecimal"),
	(159, "NumpadComma"),
	(160, "NumpadEnter"),
	(161, "NumpadEqual"),
	(212, "Lang2"),
	(213, "NonConvert"),
	(214, "Convert"),
	(215, "KanaMode"),
	(216, "IntlYen"),
	(217, "IntlRo"),
	(218, "Lang1"),
];

/// キー番号を `KeyboardEvent.code` に直す。音量など、OS に任せるキーは `None`。
pub fn code(key_code: i32) -> Option<String> {
	Some(match key_code {
		7..=16 => format!("Digit{}", key_code - 7),
		29..=54 => format!("Key{}", letter(key_code).to_ascii_uppercase()),
		131..=142 => format!("F{}", key_code - 130),
		144..=153 => format!("Numpad{}", key_code - 144),
		_ => NAMED
			.iter()
			.find(|(number, _)| *number == key_code)?
			.1
			.to_owned(),
	})
}

/// KEYCODE_A から KEYCODE_Z までの番号を小文字に直す。
fn letter(key_code: i32) -> char {
	char::from(b'a' + (key_code - 29) as u8)
}

/// キーのイベントを作る。`unicode` は、そのキーが入力する文字か 0。
pub fn event(
	key_code: i32,
	unicode: i32,
	meta: i32,
	down: bool,
	repeat_count: i32,
) -> Option<KeyEvent> {
	let code = code(key_code)?;

	Some(KeyEvent {
		down,
		key: key(key_code, unicode, &code),
		code,
		repeat: repeat_count > 0,
		modifiers: modifiers(meta),
	})
}

/// `getMetaState` の値を修飾キーに直す。
pub fn modifiers(meta: i32) -> Modifiers {
	Modifiers {
		shift: meta & META_SHIFT != 0,
		ctrl: meta & META_CTRL != 0,
		alt: meta & META_ALT != 0,
		meta: meta & META_META != 0,
	}
}

/// `KeyboardEvent.key` を作る。文字を入力しないキーは番号から決める。
fn key(key_code: i32, unicode: i32, code: &str) -> String {
	match key_code {
		160 => return "Enter".into(),
		// 左右を区別しない修飾キー。
		57..=60 | 113 | 114 | 117 | 118 => {
			let name = code.trim_end_matches("Left").trim_end_matches("Right");

			return name.to_owned();
		}
		19..=23 | 61 | 66 | 67 | 92 | 93 | 111 | 112 | 115 | 122..=124 | 131..=143 => {
			return code.to_owned();
		}
		213..=215 => return code.to_owned(),
		_ => {}
	}

	let character = u32::try_from(unicode).ok().and_then(char::from_u32);

	match character.filter(|c| !c.is_control()) {
		Some(character) => character.to_string(),
		// Ctrl と一緒に押すと文字がなくなるが、ショートカットの判定には文字が要る。
		None => match key_code {
			7..=16 => (key_code - 7).to_string(),
			29..=54 => letter(key_code).to_string(),
			_ => "Unidentified".into(),
		},
	}
}

/// 名前だけが決まっているキーのイベントを作る。
fn named(key: &str, code: &str, down: bool) -> KeyEvent {
	KeyEvent {
		down,
		key: key.into(),
		code: code.into(),
		repeat: false,
		modifiers: Modifiers::default(),
	}
}

/// 画面のキーボードの改行キーや実行キーを表すイベントを作る。
pub fn enter(down: bool) -> KeyEvent {
	named("Enter", "Enter", down)
}

/// 編集中の欄で、キーに対応する編集の命令を返す。改行は、複数行の欄だけで使える。
pub fn edit_command(event: &KeyEvent) -> Option<EditCommand> {
	let Modifiers { shift, ctrl, .. } = event.modifiers;
	let to = |to| Some(EditCommand::Move { to, extend: shift });

	match (event.code.as_str(), ctrl) {
		("Backspace", false) => Some(EditCommand::Backspace),
		("Backspace", true) => Some(EditCommand::DeleteWordBackward),
		("Delete", _) => Some(EditCommand::Delete),
		("ArrowLeft", false) => to(Motion::Left),
		("ArrowRight", false) => to(Motion::Right),
		("ArrowLeft", true) => to(Motion::WordLeft),
		("ArrowRight", true) => to(Motion::WordRight),
		("ArrowUp", false) => to(Motion::Up),
		("ArrowDown", false) => to(Motion::Down),
		("Home", false) => to(Motion::Start),
		("End", false) => to(Motion::End),
		("Home", true) => to(Motion::TextStart),
		("End", true) => to(Motion::TextEnd),
		("Enter" | "NumpadEnter", false) => Some(EditCommand::InsertNewline),
		("KeyA", true) => Some(EditCommand::SelectAll),
		("KeyC", true) => Some(EditCommand::Copy),
		("KeyX", true) => Some(EditCommand::Cut),
		("KeyV", true) => Some(EditCommand::Paste),
		("KeyZ", true) if shift => Some(EditCommand::Redo),
		("KeyZ", true) => Some(EditCommand::Undo),
		("KeyY", true) => Some(EditCommand::Redo),
		_ => None,
	}
}
