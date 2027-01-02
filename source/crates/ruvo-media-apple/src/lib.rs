//! iOS と macOS の音声と動画の再生。
//!
//! 主な機能
//! - https の URL と、アプリに含まれるファイルの再生
//! - 再生、停止、位置、音量、繰り返しの指示
//! - 状態と位置の変化の通知
//! - 動画を描画面の上に重ねるレイヤー（`video` 機能）
//!
//! すべてメインスレッドで動く。URL とファイルの内容は記録に出さない。

#[cfg(target_vendor = "apple")]
mod file;
#[cfg(target_vendor = "apple")]
mod platform;
#[cfg(target_vendor = "apple")]
mod players;

#[cfg(target_vendor = "apple")]
pub use players::{Players, Sink};
