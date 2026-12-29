//! macOS の仮想キーコードを、Web と同じ名前に直す。
//!
//! 主な機能
//! - `KeyboardEvent.code` への変換。配列に関係なく、キーの場所で決まる
//! - `KeyboardEvent.key` への変換
//!
//! 番号は HIToolbox の Events.h にある kVK_* の値で、機種が変わっても同じである。

/// 番号順の code。空文字列は使われていない番号。
#[rustfmt::skip]
const CODES: [&str; 127] = [
	// 0 から 9
	"KeyA", "KeyS", "KeyD", "KeyF", "KeyH", "KeyG", "KeyZ", "KeyX", "KeyC", "KeyV",
	// 10 から 19
	"IntlBackslash", "KeyB", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyY", "KeyT", "Digit1", "Digit2",
	// 20 から 29
	"Digit3", "Digit4", "Digit6", "Digit5", "Equal", "Digit9", "Digit7", "Minus", "Digit8", "Digit0",
	// 30 から 39
	"BracketRight", "KeyO", "KeyU", "BracketLeft", "KeyI", "KeyP", "Enter", "KeyL", "KeyJ", "Quote",
	// 40 から 49
	"KeyK", "Semicolon", "Backslash", "Comma", "Slash", "KeyN", "KeyM", "Period", "Tab", "Space",
	// 50 から 59
	"Backquote", "Backspace", "", "Escape", "MetaRight", "MetaLeft", "ShiftLeft", "CapsLock", "AltLeft", "ControlLeft",
	// 60 から 69
	"ShiftRight", "AltRight", "ControlRight", "Fn", "F17", "NumpadDecimal", "", "NumpadMultiply", "", "NumpadAdd",
	// 70 から 79
	"", "NumLock", "AudioVolumeUp", "AudioVolumeDown", "AudioVolumeMute", "NumpadDivide", "NumpadEnter", "", "NumpadSubtract", "F18",
	// 80 から 89
	"F19", "NumpadEqual", "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7",
	// 90 から 99
	"F20", "Numpad8", "Numpad9", "IntlYen", "IntlRo", "NumpadComma", "F5", "F6", "F7", "F3",
	// 100 から 109
	"F8", "F9", "Lang2", "F11", "Lang1", "F13", "F16", "F14", "", "F10",
	// 110 から 119
	"ContextMenu", "F12", "", "F15", "Insert", "Home", "PageUp", "Delete", "F4", "End",
	// 120 から 126
	"F2", "PageDown", "F1", "ArrowLeft", "ArrowRight", "ArrowDown", "ArrowUp",
];

/// 仮想キーコードを `KeyboardEvent.code` に直す。知らない番号は空文字列。
pub fn code(keycode: u16) -> &'static str {
	CODES.get(usize::from(keycode)).copied().unwrap_or_default()
}

/// `KeyboardEvent.key` を作る。
///
/// AppKit は矢印や Enter に制御文字や私用領域の文字を返すので、文字を入力しないキーは
/// 番号から決める。
pub fn key(keycode: u16, characters: &str) -> String {
	let code = code(keycode);
	let name = match code {
		"NumpadEnter" => "Enter",
		"NumLock" => "Clear",
		"Lang1" => "KanjiMode",
		"Lang2" => "Eisu",
		"Enter" | "Escape" | "Backspace" | "Tab" | "CapsLock" | "Fn" | "ContextMenu" | "Insert"
		| "Delete" | "Home" | "End" | "PageUp" | "PageDown" => code,
		_ if code.starts_with("Arrow") || code.starts_with("Audio") => code,
		// 「F」で始まる code は、ファンクションキーしかない。
		_ if code.starts_with('F') => code,
		_ if is_modifier(keycode) => code.trim_end_matches("Left").trim_end_matches("Right"),
		"" if characters.is_empty() => "Unidentified",
		// アクセント記号など、次の文字と組み合わせるキーは文字を持たない。
		_ if characters.is_empty() => "Dead",
		_ => characters,
	};

	name.to_owned()
}

/// Shift、Control、Option、Command のどれかを返す。
pub fn is_modifier(keycode: u16) -> bool {
	matches!(keycode, 54..=56 | 58..=62)
}
