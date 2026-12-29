//! Windows のキー番号を、Web と同じ名前に直す。
//!
//! 主な機能
//! - `KeyboardEvent.code` への変換。配列に関係なく、キーの場所で決まる
//! - 文字を入力しないキーの `KeyboardEvent.key` への変換
//!
//! 場所の番号は、キーボードが送る「スキャンコード セット1」の値である。

/// 拡張キーを表す印。同じ番号を、テンキーと矢印などが分け合うために付く。
pub const EXTENDED: u32 = 0x100;

/// 番号順の code。空文字列は使われていない番号。
#[rustfmt::skip]
const CODES: [&str; 128] = [
	// 0x00 から 0x07
	"", "Escape", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6",
	// 0x08 から 0x0f
	"Digit7", "Digit8", "Digit9", "Digit0", "Minus", "Equal", "Backspace", "Tab",
	// 0x10 から 0x17
	"KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI",
	// 0x18 から 0x1f
	"KeyO", "KeyP", "BracketLeft", "BracketRight", "Enter", "ControlLeft", "KeyA", "KeyS",
	// 0x20 から 0x27
	"KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon",
	// 0x28 から 0x2f
	"Quote", "Backquote", "ShiftLeft", "Backslash", "KeyZ", "KeyX", "KeyC", "KeyV",
	// 0x30 から 0x37
	"KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight", "NumpadMultiply",
	// 0x38 から 0x3f
	"AltLeft", "Space", "CapsLock", "F1", "F2", "F3", "F4", "F5",
	// 0x40 から 0x47
	"F6", "F7", "F8", "F9", "F10", "Pause", "ScrollLock", "Numpad7",
	// 0x48 から 0x4f
	"Numpad8", "Numpad9", "NumpadSubtract", "Numpad4", "Numpad5", "Numpad6", "NumpadAdd", "Numpad1",
	// 0x50 から 0x57
	"Numpad2", "Numpad3", "Numpad0", "NumpadDecimal", "PrintScreen", "", "IntlBackslash", "F11",
	// 0x58 から 0x5f
	"F12", "NumpadEqual", "", "", "", "", "", "",
	// 0x60 から 0x67
	"", "", "", "", "F13", "F14", "F15", "F16",
	// 0x68 から 0x6f
	"F17", "F18", "F19", "F20", "F21", "F22", "F23", "",
	// 0x70 から 0x77
	"KanaMode", "Lang2", "Lang1", "IntlRo", "", "", "F24", "",
	// 0x78 から 0x7f
	"", "Convert", "", "NonConvert", "", "IntlYen", "NumpadComma", "",
];

/// 場所の番号を `KeyboardEvent.code` に直す。知らない番号は空文字列。
pub fn code(place: u32) -> &'static str {
	if place & EXTENDED != 0 {
		return extended(place & !EXTENDED);
	}

	CODES.get(place as usize).copied().unwrap_or_default()
}

/// 拡張キーの code を返す。
fn extended(place: u32) -> &'static str {
	match place {
		0x10 => "MediaTrackPrevious",
		0x19 => "MediaTrackNext",
		0x1c => "NumpadEnter",
		0x1d => "ControlRight",
		0x20 => "AudioVolumeMute",
		0x22 => "MediaPlayPause",
		0x24 => "MediaStop",
		0x2e => "AudioVolumeDown",
		0x30 => "AudioVolumeUp",
		0x35 => "NumpadDivide",
		0x37 => "PrintScreen",
		0x38 => "AltRight",
		0x45 => "NumLock",
		0x46 => "Pause",
		0x47 => "Home",
		0x48 => "ArrowUp",
		0x49 => "PageUp",
		0x4b => "ArrowLeft",
		0x4d => "ArrowRight",
		0x4f => "End",
		0x50 => "ArrowDown",
		0x51 => "PageDown",
		0x52 => "Insert",
		0x53 => "Delete",
		0x5b => "MetaLeft",
		0x5c => "MetaRight",
		0x5d => "ContextMenu",
		0x67 => "BrowserRefresh",
		0x69 => "BrowserForward",
		0x6a => "BrowserBack",
		_ => "",
	}
}

/// 文字を入力しない仮想キーの `KeyboardEvent.key` を返す。文字のキーなら `None`。
pub fn named(key: u16) -> Option<&'static str> {
	Some(match key {
		0x03 => "Cancel",
		0x08 => "Backspace",
		0x09 => "Tab",
		0x0c => "Clear",
		0x0d => "Enter",
		0x10 | 0xa0 | 0xa1 => "Shift",
		0x11 | 0xa2 | 0xa3 => "Control",
		0x12 | 0xa4 | 0xa5 => "Alt",
		0x13 => "Pause",
		0x14 => "CapsLock",
		0x15 => "KanaMode",
		0x17 => "JunjaMode",
		0x19 => "KanjiMode",
		0x1b => "Escape",
		0x1c => "Convert",
		0x1d => "NonConvert",
		0x1e => "Accept",
		0x1f => "ModeChange",
		0x21 => "PageUp",
		0x22 => "PageDown",
		0x23 => "End",
		0x24 => "Home",
		0x25 => "ArrowLeft",
		0x26 => "ArrowUp",
		0x27 => "ArrowRight",
		0x28 => "ArrowDown",
		0x2c => "PrintScreen",
		0x2d => "Insert",
		0x2e => "Delete",
		0x2f => "Help",
		0x5b | 0x5c => "Meta",
		0x5d => "ContextMenu",
		0x90 => "NumLock",
		0x91 => "ScrollLock",
		0xa6 => "BrowserBack",
		0xa7 => "BrowserForward",
		0xa8 => "BrowserRefresh",
		0xad => "AudioVolumeMute",
		0xae => "AudioVolumeDown",
		0xaf => "AudioVolumeUp",
		0xb0 => "MediaTrackNext",
		0xb1 => "MediaTrackPrevious",
		0xb2 => "MediaStop",
		0xb3 => "MediaPlayPause",
		0x70..=0x87 => return function(key - 0x70),
		_ => return None,
	})
}

/// ファンクションキーの名前を返す。`index` は F1 を 0 とする。
fn function(index: u16) -> Option<&'static str> {
	const NAMES: [&str; 24] = [
		"F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14",
		"F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
	];

	NAMES.get(usize::from(index)).copied()
}
