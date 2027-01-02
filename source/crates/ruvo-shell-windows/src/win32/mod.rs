//! Win32 の上で Engine を動かす。
//!
//! 主な機能
//! - プロセスの準備と、メッセージの処理の開始
//! - Win32 に依存する各モジュールの取りまとめ
//!
//! ウィンドウ、Engine、JS はすべてメインスレッドで動く。例外は開発サーバーとの通信と、
//! 保存用の作業スレッドだけ。

mod accessibility;
mod clipboard;
mod common_controls;
mod control;
mod cursor;
mod dialog;
mod dialog_color;
mod dialog_form;
mod features;
mod ime;
mod jumplist;
mod keyboard;
mod moment;
mod os;
mod paint;
mod picture;
mod pointer;
#[cfg(feature = "native")]
mod power;
mod pressure;
mod requests;
mod settings;
mod startup;
mod status;
mod tray;
#[cfg(feature = "media")]
mod video;
#[cfg(feature = "media")]
mod video_notify;
#[cfg(feature = "native")]
mod views;
mod window;

use std::process::ExitCode;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
	DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, w};

/// ウィンドウを出し、閉じられるまでメッセージを処理する。
pub fn run() -> ExitCode {
	abort_on_panic();

	// SAFETY: ウィンドウを作る前に、メインスレッドで一度だけ呼ぶ。失敗しても、倍率と画像の
	// 展開が使えないだけなので続ける。COM はプロセスの終了まで使うので、終わりの処理は OS に任せる。
	unsafe {
		let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
		let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
	}

	match window::open() {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			report(&error);
			ExitCode::FAILURE
		}
	}
}

/// 起動できない理由を伝える。配布版には端末がないので、ウィンドウで表示する。
fn report(message: &str) {
	eprintln!("[error] {message}");

	if cfg!(not(feature = "development")) {
		// SAFETY: 文字列は呼び出しが終わるまで有効で、親のウィンドウは指定しない。
		unsafe {
			MessageBoxW(
				None,
				&HSTRING::from(message),
				w!("Ruvo"),
				MB_OK | MB_ICONERROR,
			);
		}
	}
}

/// panic したら、内容を表示して終了させる。
///
/// Win32 から呼ばれる関数の外へ巻き戻しを伝えられないため、巻き戻しが始まる前に止める。
fn abort_on_panic() {
	let report = std::panic::take_hook();

	std::panic::set_hook(Box::new(move |info| {
		report(info);
		std::process::abort();
	}));
}
