//! 文字の幅と高さの計測と、そのキャッシュ。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ruvo_platform::{FontFace, TextStyle};

use super::font_file::FontFile;

/// これを超えたら計測結果をすべて捨てる。長く動くアプリでメモリが増え続けるのを防ぐ。
const MAX_CACHED_WIDTHS: usize = 20_000;

/// 計測に影響する書式。色や下線は含まない。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FontKey {
	pub family: Rc<str>,
	size_bits: u32,
	pub weight: u16,
	pub italic: bool,
}

impl FontKey {
	/// 書式からフォントを決める部分を取り出す。
	pub fn new(style: &TextStyle) -> Self {
		Self {
			family: style.family.clone(),
			size_bits: style.size.to_bits(),
			weight: style.weight,
			italic: style.italic,
		}
	}

	/// 文字の大きさを返す。
	pub fn size(&self) -> f32 {
		f32::from_bits(self.size_bits)
	}

	/// CSS の `font` に直す。
	pub fn to_css(&self) -> String {
		let slant = if self.italic { "italic " } else { "" };

		format!("{slant}{} {}px {}", self.weight, self.size(), self.family)
	}
}

/// 基線から上と下の長さ。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FontMetrics {
	pub ascent: f32,
	pub descent: f32,
}

/// 文字を実際に計測するもの。テストでは固定幅の代役を使う。
pub trait Measure {
	/// 計測と描画で使い回す書式の番号を手放す。登録済みの書体は残す。
	fn reset_ids(&self) {}

	/// 改行を含まない文字列の幅を返す。
	fn width(&self, font: &FontKey, letter_spacing: f32, text: &str) -> f32;

	/// フォントの高さを返す。
	fn metrics(&self, font: &FontKey) -> FontMetrics;

	/// フォントを使えるようにする。以後の計測と、名前が一致しない文字の表示にも使われる。
	fn add_font(&self, file: &FontFile, bytes: &[u8]) -> Result<(), String>;

	/// ファイルごとの番号を付けて登録する。0 はホストが直接追加した書体。
	fn add_font_for(&self, _key: u32, file: &FontFile, bytes: &[u8]) -> Result<(), String> {
		self.add_font(file, bytes)
	}

	/// `@font-face` の別名で登録する。`file` がなければ `local` の名前の端末の書体を使う。
	fn add_face(
		&self,
		_key: u32,
		_face: &FontFace,
		_file: Option<&FontFile>,
		_bytes: &[u8],
		_local: &str,
	) -> Result<(), String> {
		Err("@font-face is not supported".to_owned())
	}

	/// 一覧から外れたファイルの書体を取り除く。
	fn release_fonts(&self, _keys: &[u32]) {}
}

/// 幅を決めるフォントと字間。
type WidthKey = (FontKey, u32);

/// 同じ文字列を測り直さない [`Measure`]。
pub(super) struct CachedMeasure<M> {
	inner: M,
	widths: RefCell<HashMap<WidthKey, HashMap<Box<str>, f32>>>,
	metrics: RefCell<HashMap<FontKey, FontMetrics>>,
	width_count: RefCell<usize>,
}

impl<M: Measure> CachedMeasure<M> {
	/// 空のキャッシュを作る。
	pub fn new(inner: M) -> Self {
		Self {
			inner,
			widths: RefCell::default(),
			metrics: RefCell::default(),
			width_count: RefCell::new(0),
		}
	}

	/// フォントを加え、古いフォントで測った結果を捨てる。
	pub fn add_font(&self, key: u32, file: &FontFile, bytes: &[u8]) -> Result<(), String> {
		self.inner.add_font_for(key, file, bytes)?;
		self.clear();
		Ok(())
	}

	/// `@font-face` を加え、古いフォントで測った結果を捨てる。
	pub fn add_face(
		&self,
		key: u32,
		face: &FontFace,
		file: Option<&FontFile>,
		bytes: &[u8],
		local: &str,
	) -> Result<(), String> {
		self.inner.add_face(key, face, file, bytes, local)?;
		self.clear();
		Ok(())
	}

	/// 書体を取り除き、古い幅と高さを捨てる。
	pub fn release_fonts(&self, keys: &[u32]) {
		self.inner.release_fonts(keys);
		self.clear();
	}

	/// 覚えた結果をすべて捨てる。
	pub fn clear(&self) {
		self.inner.reset_ids();
		self.widths.borrow_mut().clear();
		self.metrics.borrow_mut().clear();
		*self.width_count.borrow_mut() = 0;
	}

	/// 単語や行の幅を、覚えていればそれを使って返す。
	pub fn width(&self, style: &TextStyle, text: &str) -> f32 {
		if text.is_empty() {
			return 0.0;
		}

		let key = (FontKey::new(style), style.letter_spacing.to_bits());

		if let Some(width) = self.widths.borrow().get(&key).and_then(|map| map.get(text)) {
			return *width;
		}

		let width = self.inner.width(&key.0, style.letter_spacing, text);

		if *self.width_count.borrow() >= MAX_CACHED_WIDTHS {
			self.clear();
		}

		*self.width_count.borrow_mut() += 1;
		let mut widths = self.widths.borrow_mut();

		widths.entry(key).or_default().insert(text.into(), width);
		width
	}

	/// キャッシュに残さずに幅を測る。キャレットの計算のように一度きりの文字列に使う。
	pub fn width_once(&self, style: &TextStyle, text: &str) -> f32 {
		if text.is_empty() {
			return 0.0;
		}

		self.inner
			.width(&FontKey::new(style), style.letter_spacing, text)
	}

	/// フォントの高さを返す。
	pub fn metrics(&self, style: &TextStyle) -> FontMetrics {
		let key = FontKey::new(style);

		if let Some(metrics) = self.metrics.borrow().get(&key) {
			return *metrics;
		}

		if self.metrics.borrow().len() >= MAX_CACHED_WIDTHS {
			self.clear();
		}

		let metrics = self.inner.metrics(&key);

		self.metrics.borrow_mut().insert(key, metrics);
		metrics
	}
}
