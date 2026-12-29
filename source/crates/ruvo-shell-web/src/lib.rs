//! ブラウザで動く Web ホスト。
//!
//! 共通 Engine を WebAssembly で動かし、描画、文字、アプリの JS はブラウザに任せる。
//! `web/` の JS がイベントを受けて `ffi` の関数を呼び、この crate が Engine に渡す。
//!
//! 主な機能
//! - Engine が求める trait のブラウザ向け実装
//! - 文字の計測と行の分割
//! - IME の編集結果の反映
//!
//! ブラウザに依存しない計算は、普通のテストで確かめられるように他の OS でもビルドする。

pub mod edit;
pub mod text;

#[cfg(target_arch = "wasm32")]
mod wasm;
