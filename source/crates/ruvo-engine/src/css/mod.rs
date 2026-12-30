//! CSSの解析と、要素ごとのスタイルの計算。
//!
//! - `token`: 値の字句
//! - `sheet`: ルール、入れ子、`@media`、`@keyframes` の解析
//! - `selector`: セレクターの解析と照合
//! - `content`: `::before` と `::after` の `content` の値
//! - `length`: 計算済みの長さと割合
//! - `value`: 長さの単位、`calc()`、色、角度、時間
//! - `style`: 計算済みのスタイル
//! - `grid`: 計算済みのGridの値。一覧の読み取りは `grid_template`
//! - `clip_path`: `clip-path` の形
//! - `mask`: `mask` と `mask-*`
//! - `apply`: 宣言を計算済みのスタイルに反映する
//! - `copy`: `inherit` などのために、別のスタイルから値を写す
//! - `cascade`: 詳細度、継承、変数をまとめて1要素のスタイルを決める

pub mod apply;
mod apply_box;
mod apply_filter;
mod apply_grid;
mod apply_motion;
mod apply_paint;
pub(crate) mod apply_text;
pub mod background;
pub mod cascade;
pub mod clip_path;
pub(crate) mod color_mix;
pub(crate) mod color_space;
mod container;
mod content;
mod copy;
pub mod font_face;
pub mod grid;
mod grid_template;
pub mod length;
pub mod mask;
mod media;
mod motion_lists;
pub mod selector;
pub mod sheet;
pub mod style;
mod supports;
pub mod token;
pub mod value;
