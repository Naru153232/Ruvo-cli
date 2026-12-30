//! CSS の `@font-face` を、文字の配置に伝える形。

use std::sync::Arc;

/// `@font-face` の書体の指定。`None` はファイルが持つ値を使う。
#[derive(Debug, Clone, PartialEq)]
pub struct FontFace {
	/// `font-family` に書く別名。
	pub family: String,
	/// 太さの範囲。1 つだけなら両端が同じ値になる。
	pub weight: Option<(u16, u16)>,
	/// 斜体か。`oblique` は角度を区別せず斜体とする。
	pub italic: Option<bool>,
	/// `unicode-range` の範囲 (両端を含む)。空ならすべての文字。
	pub unicode_range: Vec<(u32, u32)>,
}

/// `@font-face` の書体の中身。
#[derive(Debug, Clone, Copy)]
pub enum FontFaceSource<'a> {
	/// アプリに同梱したファイル。
	Data(&'a Arc<Vec<u8>>),
	/// `local()` に書いた、端末にある書体の名前。
	Local(&'a str),
}
