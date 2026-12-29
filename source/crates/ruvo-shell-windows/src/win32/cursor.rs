//! マウスカーソルの形を Win32 の値に直す。

use ruvo_platform::Cursor;
use windows::Win32::UI::WindowsAndMessaging::{
	IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENS, IDC_SIZEWE,
	IDC_WAIT, LoadCursorW, SetCursor,
};

/// カーソルを表示する。Windows にない形は、近いもので代用する。
pub fn show(cursor: Cursor) {
	let name = match cursor {
		Cursor::Default => Some(IDC_ARROW),
		Cursor::Pointer => Some(IDC_HAND),
		Cursor::Text => Some(IDC_IBEAM),
		// つかむ形は標準のカーソルにないので、移動の形を使う。
		Cursor::Grab | Cursor::Grabbing | Cursor::Move => Some(IDC_SIZEALL),
		Cursor::NotAllowed => Some(IDC_NO),
		Cursor::Crosshair => Some(IDC_CROSS),
		Cursor::Wait => Some(IDC_WAIT),
		Cursor::ColResize => Some(IDC_SIZEWE),
		Cursor::RowResize => Some(IDC_SIZENS),
		Cursor::None => None,
	};

	// SAFETY: OS が用意する共有のカーソルだけを読み込む。共有のものは解放しなくてよい。
	unsafe {
		let shape = name.and_then(|name| LoadCursorW(None, name).ok());

		SetCursor(shape);
	}
}
