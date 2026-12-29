//! Linux 用ホストの実行ファイル。
//!
//! 主な機能
//! - Wayland か X11 のウィンドウでアプリを起動する

#[cfg(not(target_os = "linux"))]
use ruvo_platform::msg;
#[cfg(target_os = "linux")]
mod linux;

/// アプリを起動する。ウィンドウを閉じるまで戻らない。
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
	linux::run()
}

/// Linux 以外では動かせないことを伝える。ワークスペース全体のビルドを通すために置いている。
#[cfg(not(target_os = "linux"))]
fn main() {
	eprintln!("{}", msg!("build.linux_only"));
	std::process::exit(1);
}
