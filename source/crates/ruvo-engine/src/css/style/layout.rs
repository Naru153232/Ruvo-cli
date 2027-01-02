//! 要素の大きさ、配置、枠線とスクロール領域の計算に使う値。

use std::rc::Rc;

use ruvo_platform::Insets;

use super::placement::{
	Align, Clear, ContainerType, Direction, Display, Float, Justify, Outer, Overflow, Overscroll,
	Position, VerticalAlign, Wrap,
};
use crate::css::grid::{GridLine, GridStyle, SubgridNames};
use crate::css::value::Length;

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutStyle {
	pub display: Display,
	/// 親の中での並び方。flex と grid の子では使わない。
	pub outer: Outer,
	/// `flow-root` か。中の浮動要素を外へはみ出させない。
	pub flow_root: bool,
	pub float: Float,
	pub clear: Clear,
	pub direction: Direction,
	pub wrap: Wrap,
	pub justify_content: Justify,
	pub align_content: Justify,
	pub align_items: Align,
	/// `None` は親の `align-items` に従う。
	pub align_self: Option<Align>,
	pub vertical_align: VerticalAlign,
	/// 列の中での横の揃え方。Gridの子にだけ効く。
	pub justify_items: Align,
	pub justify_self: Option<Align>,
	/// `None` は、Gridの指定がどれも初期値。
	pub grid: Option<Rc<GridStyle>>,
	/// 置く範囲の、始まりと終わりの線。
	pub grid_column: [GridLine; 2],
	pub grid_row: [GridLine; 2],
	pub order: i32,
	pub grow: f32,
	pub shrink: f32,
	/// 外側の `None` は `auto`。
	pub basis: Option<Length>,
	/// `basis` が割合か。0%と0pxは、親の高さが決まっていないときの扱いが違う。
	pub basis_percent: bool,
	pub row_gap: Length,
	pub column_gap: Length,
	/// 間隔を書いたか。書いていない `subgrid` は、親の間隔を使う。
	pub own_row_gap: bool,
	pub own_column_gap: bool,
	pub width: Option<Length>,
	pub height: Option<Length>,
	pub min_width: Option<Length>,
	pub min_height: Option<Length>,
	pub max_width: Option<Length>,
	pub max_height: Option<Length>,
	pub aspect_ratio: Option<f32>,
	pub border_box: bool,
	/// 並びは上、右、下、左。`None` は `auto`。
	pub margin: [Option<Length>; 4],
	pub padding: [Length; 4],
	/// 実際に使う枠線の幅。線の種類が `none` の辺は0。`border_line` から求める。
	pub border: [f32; 4],
	pub border_line: [Line; 4],
	pub position: Position,
	pub inset: [Option<Length>; 4],
	pub overflow_x: Overflow,
	pub overflow_y: Overflow,
	pub overscroll_x: Overscroll,
	pub overscroll_y: Overscroll,
	/// 子孫の `@container` が大きさを調べる要素か。
	pub container: ContainerType,
	pub container_name: Vec<Rc<str>>,
}

/// 枠線と輪郭の、書かれた幅と種類。どちらを先に書いても同じ結果になるよう、別々に持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
	pub width: f32,
	/// 線の種類が `none` でないか。
	pub visible: bool,
	/// 描くときの線の種類。
	pub kind: LineKind,
}

/// 枠線と輪郭の線の種類。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineKind {
	#[default]
	Solid,
	Dashed,
	Dotted,
	Double,
	Groove,
	Ridge,
	Inset,
	Outset,
}

impl LineKind {
	/// 線に沿って途切れる種類かを返す。
	pub fn is_broken(self) -> bool {
		matches!(self, Self::Dashed | Self::Dotted)
	}

	/// 線の間から、下の背景が見えるかを返す。
	pub fn has_gaps(self) -> bool {
		self.is_broken() || self == Self::Double
	}
}

impl Default for Line {
	/// CSSの初期値の `medium none` を返す。
	fn default() -> Self {
		Self {
			width: 3.0,
			visible: false,
			kind: LineKind::Solid,
		}
	}
}

impl Line {
	/// 実際に使う幅を返す。
	pub fn used_width(self) -> f32 {
		if self.visible { self.width } else { 0.0 }
	}
}

impl Default for LayoutStyle {
	/// CSSの初期値を返す。`box-sizing` だけは `border-box` にする。
	fn default() -> Self {
		Self {
			display: Display::Block,
			outer: Outer::Block,
			flow_root: false,
			float: Float::None,
			clear: Clear::None,
			direction: Direction::Row,
			wrap: Wrap::NoWrap,
			justify_content: Justify::Stretch,
			align_content: Justify::Stretch,
			align_items: Align::Stretch,
			align_self: None,
			vertical_align: VerticalAlign::Baseline,
			justify_items: Align::Stretch,
			justify_self: None,
			grid: None,
			grid_column: Default::default(),
			grid_row: Default::default(),
			order: 0,
			grow: 0.0,
			shrink: 1.0,
			basis: None,
			basis_percent: false,
			row_gap: Length::ZERO,
			column_gap: Length::ZERO,
			own_row_gap: false,
			own_column_gap: false,
			width: None,
			height: None,
			min_width: None,
			min_height: None,
			max_width: None,
			max_height: None,
			aspect_ratio: None,
			border_box: true,
			margin: [Some(Length::ZERO); 4],
			padding: [Length::ZERO; 4],
			border: [0.0; 4],
			border_line: [Line::default(); 4],
			position: Position::Static,
			inset: [None; 4],
			overflow_x: Overflow::Visible,
			overflow_y: Overflow::Visible,
			overscroll_x: Overscroll::Auto,
			overscroll_y: Overscroll::Auto,
			container: ContainerType::Normal,
			container_name: Vec::new(),
		}
	}
}

impl LayoutStyle {
	/// スクロールする要素かを返す。`hidden` も、アプリからは動かせるので含む。
	pub fn scrolls(&self) -> bool {
		let scrolls = |overflow| matches!(overflow, Overflow::Hidden | Overflow::Scroll);

		scrolls(self.overflow_x) || scrolls(self.overflow_y)
	}

	/// 横と縦のそれぞれを切り抜くかを返す。`clip` の他は、片方の指定でも両方を切り抜く。
	pub fn clip_axes(&self) -> [bool; 2] {
		match self.scrolls() {
			true => [true; 2],
			false => [self.overflow_x, self.overflow_y].map(|axis| axis == Overflow::Clip),
		}
	}

	/// 主軸が横かを返す。`block` は縦に並べる。
	pub fn is_row(&self) -> bool {
		self.display == Display::Flex
			&& matches!(self.direction, Direction::Row | Direction::RowReverse)
	}

	/// 辺の枠線の幅と種類を書き換え、使う幅を求め直す。
	pub(in crate::css) fn set_border(&mut self, side: usize, change: impl FnOnce(&mut Line)) {
		change(&mut self.border_line[side]);
		self.border[side] = self.border_line[side].used_width();
	}

	/// 枠線の幅を返す。
	pub fn border_insets(&self) -> Insets {
		let [top, right, bottom, left] = self.border;

		Insets {
			top,
			right,
			bottom,
			left,
		}
	}

	/// 通常の並びから外れるかを返す。
	pub fn is_out_of_flow(&self) -> bool {
		matches!(self.position, Position::Absolute | Position::Fixed)
	}

	/// 片側に寄せる指定が効くかを返す。親がブロックでなければ使わない。
	pub fn is_float(&self) -> bool {
		self.float != Float::None && !self.is_out_of_flow()
	}

	/// 中と外の浮動要素が、互いに影響しない要素かを返す。
	pub fn isolates_floats(&self) -> bool {
		self.flow_root
			|| self.display != Display::Block
			|| self.outer == Outer::InlineBox
			|| self.container != ContainerType::Normal
			|| self.scrolls()
			|| self.is_out_of_flow()
			|| self.is_float()
	}

	/// `axis` の線を親の Grid と共有する指定があれば返す。0が列、1が行。
	pub fn subgrid(&self, axis: usize) -> Option<&SubgridNames> {
		if self.display != Display::Grid || self.container != ContainerType::Normal {
			return None;
		}

		let grid = self.grid.as_deref()?;

		[&grid.columns, &grid.rows][axis].subgrid.as_ref()
	}
}
