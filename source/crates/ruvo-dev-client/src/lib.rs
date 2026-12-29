//! 開発サーバーとの接続。更新をJSONのまま受け取り、Engineの返事を送る。
//!
//! 開発のときだけ使う。リリースするアプリには含めない。

mod config;
mod link;

pub use config::{ConfigError, DevConfig};
pub use link::{DevLink, LinkEvent};
