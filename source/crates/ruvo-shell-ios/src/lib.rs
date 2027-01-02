//! iOS / iPadOS 用ホストのうち、UIKit に依存しない部分。
//!
//! 主な機能
//! - 指と pointerId の対応
//! - キーボードに隠れる高さの計算
//! - 物理キーの名前
//! - 色と日付の一覧の、文字の値との変換
//!
//! ここに置いたものは、iOS 以外の環境でもビルドとテストができる。

pub mod back;
pub mod capture;
pub mod decoding;
pub mod keys;
pub mod overlay;
pub mod pointers;
pub mod presentation;
pub mod speech;
pub mod transition;
pub mod values;
pub mod viewport;
