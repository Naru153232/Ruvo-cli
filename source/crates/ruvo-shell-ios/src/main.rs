//! iOS / iPadOS 用ホストの実行ファイル。
//!
//! 主な機能
//! - UIKit のアプリを起動する

#[cfg(not(target_os = "ios"))]
use ruvo_platform::msg;
#[cfg(target_os = "ios")]
mod ios;

/// アプリを起動する。UIKit が終了させるまで戻らない。
#[cfg(target_os = "ios")]
fn main() {
	ios::run();
}

/// iOS 以外では動かせないことを伝える。ワークスペース全体のビルドを通すために置いている。
#[cfg(not(target_os = "ios"))]
fn main() {
	eprintln!("{}", msg!("build.ios_only"));
	std::process::exit(1);
}
