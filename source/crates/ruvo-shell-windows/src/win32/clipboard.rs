//! クリップボードの文字の読み書き。

use std::thread;
use std::time::Duration;

use ruvo_platform::DeviceError;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
	CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
	GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// ほかのアプリが使用中のときに、開き直す回数と間隔。
const ATTEMPTS: usize = 5;
const INTERVAL: Duration = Duration::from_millis(5);

/// 開いているクリップボード。破棄すると閉じる。
struct Clipboard;

impl Clipboard {
	/// 開く。ほかのアプリが使い続けていれば `None`。
	fn open(window: HWND) -> Option<Self> {
		for attempt in 0..ATTEMPTS {
			if attempt > 0 {
				thread::sleep(INTERVAL);
			}

			// SAFETY: 自分のウィンドウを持ち主として開く。成功したら Drop で必ず閉じる。
			if unsafe { OpenClipboard(Some(window)) }.is_ok() {
				return Some(Self);
			}
		}

		None
	}
}

impl Drop for Clipboard {
	/// ほかのアプリが使えるように閉じる。
	fn drop(&mut self) {
		// SAFETY: open が成功したときだけ、この値が存在する。
		let _ = unsafe { CloseClipboard() };
	}
}

/// 文字を読む。文字が入っていなければ `None`。
pub fn read(window: HWND) -> Option<String> {
	let _clipboard = Clipboard::open(window)?;

	// SAFETY: メモリはクリップボードが所有し、閉じるまで有効である。GlobalSize が返す範囲だけを
	// 読み、終わりの印がなくても外へは出ない。
	unsafe {
		let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into()).ok()?.0);
		let start = GlobalLock(memory).cast::<u16>();

		if start.is_null() {
			return None;
		}

		let units = std::slice::from_raw_parts(start, GlobalSize(memory) / size_of::<u16>());
		let end = units.iter().position(|unit| *unit == 0);
		let text = String::from_utf16_lossy(&units[..end.unwrap_or(units.len())]);
		let _ = GlobalUnlock(memory);

		Some(text)
	}
}

/// 文字を書く。OS が受理しなければ、その理由を返す。
pub fn write(window: HWND, text: &str) -> Result<(), DeviceError> {
	let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
	let _clipboard = Clipboard::open(window).ok_or(DeviceError::Busy)?;

	// SAFETY: 確保した領域は units と同じ大きさで、書き終えてから渡す。SetClipboardData が成功すると
	// 所有権は OS に移り、失敗したときだけここで解放する。
	unsafe {
		let memory =
			GlobalAlloc(GMEM_MOVEABLE, size_of_val(&*units)).map_err(|_| DeviceError::TooLarge)?;
		let start = GlobalLock(memory).cast::<u16>();

		if start.is_null() {
			let _ = GlobalFree(Some(memory));

			return Err(DeviceError::Io);
		}

		start.copy_from_nonoverlapping(units.as_ptr(), units.len());
		let _ = GlobalUnlock(memory);
		let result = EmptyClipboard()
			.and_then(|()| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))));

		if result.is_err() {
			let _ = GlobalFree(Some(memory));

			return Err(DeviceError::Denied);
		}
	}

	Ok(())
}
