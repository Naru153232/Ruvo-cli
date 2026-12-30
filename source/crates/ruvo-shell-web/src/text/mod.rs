//! ブラウザの計測結果を使って段落を配置する。
//!
//! 主な機能
//! - [`TextSystem`](ruvo_platform::TextSystem) の実装
//! - 行の分割、揃え、省略
//! - キャレットと選択範囲の計算
//! - 書く向きの混ざった行の並びと、見た目の左右への移動
//!
//! 字形はブラウザが選ぶ。右から左へ書く文字は、向きが同じまとまりに分けて並べる。

mod around;
mod bidi;
mod boxes;
mod font_collection;
mod font_file;
mod lines;
mod measure;
mod movement;
mod query;
mod system;

pub use font_collection::FontParts;
pub use font_file::{FontFile, css_string};
pub use measure::{FontKey, FontMetrics, Measure};
pub use system::BrowserText;
