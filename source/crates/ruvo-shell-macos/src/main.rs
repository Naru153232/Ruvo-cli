//! macOS 用ホストの実行ファイル。
//!
//! 主な機能
//! - AppKit のアプリを起動する

#[cfg(not(target_os = "macos"))]
use ruvo_platform::msg;
#[cfg(target_os = "macos")]
mod macos;

/// アプリを起動する。ウィンドウを閉じるか、終了を選ぶまで戻らない。
#[cfg(target_os = "macos")]
fn main() {
	macos::run();
}

/// macOS 以外では動かせないことを伝える。ワークスペース全体のビルドを通すために置いている。
#[cfg(not(target_os = "macos"))]
fn main() {
	eprintln!("{}", msg!("build.macos_only"));
	std::process::exit(1);
}
