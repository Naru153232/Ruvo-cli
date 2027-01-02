//! 背景、枠線、影、画像など、描画のための値。

use std::rc::Rc;

use ruvo_platform::{Color, Filter, LineShape};

use super::layout::{LayoutStyle, Line};
use super::transform::TransformOp;
use crate::css::background::Backgrounds;
use crate::css::clip_path::ClipPath;
use crate::css::mask::Masks;
use crate::css::value::Length;

#[derive(Debug, Clone, PartialEq)]
pub struct PaintStyle {
	pub background: Color,
	/// 背景の画像とグラデーション。すべて初期値なら `None`。
	pub backgrounds: Option<Rc<Backgrounds>>,
	/// `clip-path`。中身も含めて、この形の内側だけを見せる。
	pub clip_path: Option<Rc<ClipPath>>,
	/// `mask` と `mask-*`。すべて初期値なら `None`。
	pub mask: Option<Rc<Masks>>,
	pub filter: Vec<Filter>,
	pub backdrop_filter: Vec<Filter>,
	/// 上、右、下、左の枠線の色。`None` は文字の色。
	pub border_color: [Option<Color>; 4],
	/// 色を `oklch()` などの Oklab で混ぜる書き方で指定したか。枠線は `border_color` と同じ順。
	pub wide_background: bool,
	pub wide_border: [bool; 4],
	/// 左上から時計回りの、横と縦の半径。
	pub radius: [[Length; 2]; 4],
	pub shadows: Vec<Shadow>,
	pub outline: Option<Outline>,
	/// 書かれた輪郭の値。描く値の `outline` はここから求める。
	pub outline_line: Line,
	pub outline_offset: f32,
	/// `None` は文字の色。
	pub outline_color: Option<Color>,
	/// この要素が文字に引く線。描く値の `decorations` はここから求める。
	pub text_line: TextLine,
	/// `user-select: contain`。中から始めた選択を、外へ広げない。
	pub contains_selection: bool,
	pub opacity: f32,
	pub transform: Vec<TransformOp>,
	/// `translate`、`rotate`、`scale`。`none` は空、指定があれば1つだけ入る。この順で `transform` の外側に掛かる。
	pub translate: Vec<TransformOp>,
	pub rotate: Vec<TransformOp>,
	pub scale: Vec<TransformOp>,
	pub origin: [Length; 2],
	/// `transform-origin` の奥行き。
	pub origin_depth: f32,
	/// 子を見る視点までの距離。`None` は遠近を付けない。
	pub perspective: Option<f32>,
	/// 子を見る視点の位置。
	pub perspective_origin: [Length; 2],
	/// `transform-style: preserve-3d`。子を同じ空間に置く。
	pub keeps_depth: bool,
	/// `backface-visibility: hidden`。
	pub hides_back: bool,
	/// `None` は `auto`。
	pub z_index: Option<i32>,
	/// 祖先に関係なく、すべての要素の手前に出すか。SDK の重ねる部品だけが使う。
	pub top_layer: bool,
	/// 背景が透明なら、祖先の背景色(なければ白)で塗るか。SDK の画面の移り変わりだけが使う。
	pub page_fill: bool,
	pub ellipsis: bool,
	/// `line-clamp` の行数と、切った行の末尾に「…」を付けるか。
	pub line_clamp: Option<(u32, bool)>,
	pub object_fit: ObjectFit,
	/// 画像の透けていない部分を塗る色。`None` は画像の色のまま。
	pub tint_color: Option<Color>,
}

/// `text-decoration` の値。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextLine {
	/// 下線、上の線、取り消し線を引くか。
	pub places: [bool; 3],
	pub shape: LineShape,
	/// `None` は文字の色。
	pub color: Option<Color>,
	/// 割合は文字の大きさが基準。`None` はフォントに任せる。
	pub thickness: Option<Length>,
	/// 文字の `decorations` の先頭にある、親から受け継いだ線の数。
	pub inherited: usize,
}

impl PaintStyle {
	/// 文中の要素が、文字の他に描くものを持つかを返す。
	pub fn has_box(&self, layout: &LayoutStyle) -> bool {
		self.background.a > 0.0
			|| self.has_background_image()
			|| self.outline.is_some()
			|| !self.shadows.is_empty()
			|| !self.backdrop_filter.is_empty()
			|| layout.border.iter().any(|width| *width > 0.0)
	}
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
	pub x: f32,
	pub y: f32,
	pub blur: f32,
	pub spread: f32,
	pub color: Color,
	/// 色を Oklab で混ぜる書き方で指定したか。
	pub wide: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
	pub width: f32,
	pub offset: f32,
	pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectFit {
	Fill,
	Contain,
	Cover,
	None,
	ScaleDown,
}

impl Default for PaintStyle {
	/// CSSの初期値を返す。
	fn default() -> Self {
		Self {
			background: Color::TRANSPARENT,
			backgrounds: None,
			clip_path: None,
			mask: None,
			filter: Vec::new(),
			backdrop_filter: Vec::new(),
			border_color: [None; 4],
			wide_background: false,
			wide_border: [false; 4],
			radius: [[Length::ZERO; 2]; 4],
			shadows: Vec::new(),
			outline: None,
			outline_line: Line::default(),
			outline_offset: 0.0,
			outline_color: None,
			text_line: TextLine::default(),
			contains_selection: false,
			opacity: 1.0,
			transform: Vec::new(),
			translate: Vec::new(),
			rotate: Vec::new(),
			scale: Vec::new(),
			origin: [Length::percent(0.5); 2],
			origin_depth: 0.0,
			perspective: None,
			perspective_origin: [Length::percent(0.5); 2],
			keeps_depth: false,
			hides_back: false,
			z_index: None,
			top_layer: false,
			page_fill: false,
			ellipsis: false,
			line_clamp: None,
			object_fit: ObjectFit::Fill,
			tint_color: None,
		}
	}
}
