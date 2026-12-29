//! winit のキーを、Web と同じ名前に直す。
//!
//! 主な機能
//! - `KeyboardEvent.code` への変換。配列に関係なく、キーの場所で決まる
//! - `KeyboardEvent.key` への変換
//! - 修飾キー自身を押したときの状態の補正

use ruvo_platform::Modifiers;
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

/// `KeyboardEvent.code` を作る。知らないキーは空文字列。
///
/// winit の名前は Web と同じで、Windows キーだけが違う。
pub fn code(key: PhysicalKey) -> String {
	match key {
		PhysicalKey::Code(KeyCode::SuperLeft) => "MetaLeft".to_owned(),
		PhysicalKey::Code(KeyCode::SuperRight) => "MetaRight".to_owned(),
		PhysicalKey::Code(code) => format!("{code:?}"),
		PhysicalKey::Unidentified(_) => String::new(),
	}
}

/// `KeyboardEvent.key` を作る。
pub fn key(key: &Key) -> String {
	match key {
		Key::Named(NamedKey::Space) => " ".to_owned(),
		Key::Named(NamedKey::Super) => "Meta".to_owned(),
		Key::Named(named) => format!("{named:?}"),
		Key::Character(text) => text.to_string(),
		Key::Dead(_) => "Dead".to_owned(),
		Key::Unidentified(_) => "Unidentified".to_owned(),
	}
}

/// 押されている修飾キーを Engine の形にする。
pub fn modifiers(state: ModifiersState) -> Modifiers {
	Modifiers {
		shift: state.shift_key(),
		ctrl: state.control_key(),
		alt: state.alt_key(),
		meta: state.super_key(),
	}
}

/// `key` が修飾キーなら、押したか離した後の状態に直す。
///
/// 修飾キーの状態は、キー自身のイベントより後に届くことがある。
pub fn with_key(modifiers: Modifiers, key: &str, down: bool) -> Modifiers {
	let mut modifiers = modifiers;

	match key {
		"Shift" => modifiers.shift = down,
		"Control" => modifiers.ctrl = down,
		"Alt" => modifiers.alt = down,
		"Meta" => modifiers.meta = down,
		_ => {}
	}

	modifiers
}
