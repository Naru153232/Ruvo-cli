//! macOS 用ホストのうち、AppKit に依存しない部分。
//!
//! 主な機能
//! - 物理キーの名前と、押されているキーの管理
//! - AppKit の編集コマンドと Engine の編集コマンドの対応
//! - マウスのボタンとホイールの解釈
//! - 画像を展開する大きさと向きの決定
//! - 支援技術に知らせるフォーカスの移動の判定と、座標の変換
//! - 自動で読み上げる内容の決定
//!
//! ここに置いたものは、macOS 以外の環境でもビルドとテストができる。

pub mod announce;
pub mod commands;
pub mod focus;
pub mod geometry;
pub mod keyboard;
pub mod keys;
pub mod mouse;
pub mod picture;
