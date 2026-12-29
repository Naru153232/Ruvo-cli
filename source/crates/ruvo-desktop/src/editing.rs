//! 入力欄で使うキーを、Engine の編集の命令に直す。
//!
//! 主な機能
//! - Windows と Linux で共通の、移動、選択、削除のキー
//! - Ctrl を使うコピー、貼り付け、元に戻すなどのショートカット

use ruvo_engine::{EditCommand, Motion};
use ruvo_platform::KeyEvent;

/// 押したキーを命令の並びに直す。編集に使わないキーなら空になる。
///
/// `selected` は、選択中の文字があるかを表す。
pub fn edit_commands(event: &KeyEvent, selected: bool) -> Vec<EditCommand> {
	let modifiers = event.modifiers;

	if !event.down || modifiers.alt || modifiers.meta {
		return Vec::new();
	}

	if modifiers.ctrl {
		return with_control(event, selected);
	}

	let command = match &*event.key {
		"Delete" if modifiers.shift => EditCommand::Cut,
		"Insert" if modifiers.shift => EditCommand::Paste,
		"Delete" => EditCommand::Delete,
		"Backspace" => EditCommand::Backspace,
		"Enter" => EditCommand::InsertNewline,
		"Undo" => EditCommand::Undo,
		"Redo" => EditCommand::Redo,
		"Copy" => EditCommand::Copy,
		"Cut" => EditCommand::Cut,
		"Paste" => EditCommand::Paste,
		key => return motion(key, modifiers.shift).into_iter().collect(),
	};

	vec![command]
}

/// Ctrl を押しながら使うキーを命令に直す。
fn with_control(event: &KeyEvent, selected: bool) -> Vec<EditCommand> {
	let shift = event.modifiers.shift;
	let moved = |to| EditCommand::Move { to, extend: shift };
	let command = match &*event.key {
		"ArrowLeft" => moved(Motion::WordLeft),
		"ArrowRight" => moved(Motion::WordRight),
		"Home" => moved(Motion::TextStart),
		"End" => moved(Motion::TextEnd),
		"Insert" => EditCommand::Copy,
		"Backspace" => EditCommand::DeleteWordBackward,
		"Delete" if selected => EditCommand::Delete,
		"Delete" => {
			let select = EditCommand::Move {
				to: Motion::WordRight,
				extend: true,
			};

			return vec![select, EditCommand::Delete];
		}
		_ => match letter(event) {
			Some('a') => EditCommand::SelectAll,
			Some('c') => EditCommand::Copy,
			Some('x') => EditCommand::Cut,
			Some('v') => EditCommand::Paste,
			Some('z') if shift => EditCommand::Redo,
			Some('z') => EditCommand::Undo,
			Some('y') => EditCommand::Redo,
			_ => return Vec::new(),
		},
	};

	vec![command]
}

/// ショートカットの文字を小文字で返す。英字を持たない配列では、キーの場所で決める。
fn letter(event: &KeyEvent) -> Option<char> {
	let mut characters = event.key.chars();
	let typed = characters.next().filter(|_| characters.next().is_none());

	match typed {
		Some(typed) if typed.is_ascii() => Some(typed.to_ascii_lowercase()),
		_ => {
			let place = event.code.strip_prefix("Key")?;

			place.chars().next().map(|place| place.to_ascii_lowercase())
		}
	}
}

/// 修飾キーなしの移動を命令に直す。
fn motion(key: &str, extend: bool) -> Option<EditCommand> {
	let to = match key {
		"ArrowLeft" => Motion::Left,
		"ArrowRight" => Motion::Right,
		"ArrowUp" => Motion::Up,
		"ArrowDown" => Motion::Down,
		"Home" => Motion::Start,
		"End" => Motion::End,
		_ => return None,
	};

	Some(EditCommand::Move { to, extend })
}
