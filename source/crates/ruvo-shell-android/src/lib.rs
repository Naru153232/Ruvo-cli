//! 共通 Engine を Android で動かすホスト。
//!
//! 主な機能
//! - Java 側（java/）から呼ばれる JNI の入口
//! - 入力、画面の状態、IME を Engine の形に直す処理
//! - 開発サーバーへの接続と描画
//!
//! Android に依存するのは window.rs と、bridge.rs の一部だけで、残りはどの OS でもテストできる。

mod bridge;
#[cfg(feature = "development")]
pub mod config;
pub mod control;
pub mod host;
pub mod keys;
pub mod motion;
pub mod output;
pub mod picture;
mod platform;
pub mod services;
#[cfg(not(feature = "development"))]
pub mod startup;
pub mod text;
pub mod viewport;
#[cfg(target_os = "android")]
mod window;
