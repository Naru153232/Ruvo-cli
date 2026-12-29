//! Windows 用ホストの実行ファイル。
//!
//! 主な機能
//! - Win32 のアプリを起動する

// 配布版ではコンソールのウィンドウを出さない。開発版は、記録を起動した端末に表示する。
#![cfg_attr(not(feature = "development"), windows_subsystem = "windows")]

#[cfg(windows)]
mod win32;

/// アプリを起動する。ウィンドウを閉じるまで戻らない。
#[cfg(windows)]
fn main() -> std::process::ExitCode {
	win32::run()
}

/// Windows 以外では動かせないことを伝える。ワークスペース全体のビルドを通すために置いている。
#[cfg(not(windows))]
fn main() {
	eprintln!("Build ruvo-shell-windows for Windows. See README.md");
	std::process::exit(1);
}
