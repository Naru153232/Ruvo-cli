//! 計算済みのスタイル。長さはピクセルと割合になり、変数と単位は残っていない。

use std::rc::Rc;

use ruvo_platform::{
	Color, Cursor, Decoration, Filter, Insets, LinePlace, LineShape, Point, TabSize, Tabs,
	TextAlign, TextShadow, TextStyle, Transform,
};

use super::background::Backgrounds;
use super::clip_path::ClipPath;
use super::grid::{GridLine, GridStyle, SubgridNames};
use super::mask::Masks;
use super::motion_lists::MotionLists;
use super::token::Vars;
use super::value::Length;
use crate::motion::mix_matrix;
use crate::space::{Space, mix_space};
use crate::text_transform::TextTransform;

/// 1要素の計算済みのスタイル。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Style {
	/// 配置に影響する値。変わったら配置をやり直す。
	pub layout: LayoutStyle,
	/// 文字に関する値。子に継承する。
	pub text: InheritedStyle,
	/// 見た目だけの値。変わっても描き直すだけでよい。
	pub paint: PaintStyle,
	pub motion: Motion,
}

/// 最近計算したスタイルを覚える数。一覧の行のように、同じ値の要素が続くときに共有できれば足りる。
const RECENT_STYLES: usize = 16;

thread_local! {
	/// 初期値のスタイル。まだ計算していない要素と文字列が、同じ領域を共有する。
	static INITIAL: Rc<Style> = Rc::default();
}

impl Style {
	/// 初期値のスタイルを返す。新しい領域を確保せず、同じスレッドのすべての要素で共有する。
	pub fn initial() -> Rc<Self> {
		INITIAL.with(Rc::clone)
	}
}

/// 最近計算したスタイル。値の同じ要素が、同じ領域を共有するために使う。
///
/// スタイルは1つが大きいので、要素ごとに持つと、行の多い一覧ではメモリの大半を占める。
#[derive(Default)]
pub struct RecentStyles {
	styles: Vec<Rc<Style>>,
	/// 次に入れ替える位置。
	next: usize,
}

impl RecentStyles {
	/// 同じ値のスタイルを覚えていればそれを返し、なければ `style` を覚えて返す。
	pub fn share(&mut self, style: Style) -> Rc<Style> {
		if let Some(known) = self.styles.iter().find(|known| ***known == style) {
			return known.clone();
		}

		let style = Rc::new(style);

		if self.styles.len() < RECENT_STYLES {
			self.styles.push(style.clone());
		} else {
			self.styles[self.next] = style.clone();
			self.next = (self.next + 1) % RECENT_STYLES;
		}

		style
	}
}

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

/// `container-type`。大きさを調べる向きは、中身の大きさに影響されない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerType {
	Normal,
	/// 幅だけ。
	InlineSize,
	/// 幅と高さ。
	Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
	/// 子を上から順に並べる。余白は相殺しない。
	Block,
	Flex,
	Grid,
	/// 自分の箱を作らず、子を親に直接並べる。
	Contents,
	None,
}

/// 文章を周りに回り込ませて、片側に寄せるか。`inline-start` などは、読むときに左右へ直す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Float {
	None,
	Left,
	Right,
}

/// 前にある、どちら側の浮動要素より下に置くか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clear {
	None,
	Left,
	Right,
	Both,
}

/// 要素が親の中でどう並ぶか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outer {
	/// 1つで1行を使う。
	Block,
	/// 文章の一部になる。`display: inline`。
	Inline,
	/// 大きさを持つ箱のまま行に並ぶ。`inline-block`、`inline-flex`、`inline-grid`。
	InlineBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
	Row,
	RowReverse,
	Column,
	ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
	NoWrap,
	Wrap,
	WrapReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
	/// 書字方向の始まり。並びを逆にしても変わらない。
	Start,
	/// 書字方向の終わり。
	End,
	/// 画面の左。
	Left,
	/// 画面の右。
	Right,
	/// 並びの始まり。逆向きの並びでは反対側になる。
	FlexStart,
	/// 並びの終わり。
	FlexEnd,
	Center,
	Between,
	Around,
	Evenly,
	Stretch,
}

impl Justify {
	/// 並びの始まりを `Start`、終わりを `End` として、寄せる側を表し直す。
	/// `horizontal` は横に並べるか、`reverse` は逆向きに並べるか。
	pub fn along(self, horizontal: bool, reverse: bool, rtl: bool) -> Self {
		let side = match self {
			// 縦の並びでは、左右の指定は `start` と同じになる。
			Self::Left | Self::Right if !horizontal => Self::Start,
			Self::Left if rtl => Self::End,
			Self::Left => Self::Start,
			Self::Right if rtl => Self::Start,
			Self::Right => Self::End,
			other => other,
		};

		match side {
			Self::Start if reverse => Self::End,
			Self::End if reverse => Self::Start,
			Self::FlexStart => Self::Start,
			Self::FlexEnd => Self::End,
			other => other,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
	/// 書字方向の始まり。`wrap-reverse` でも変わらない。
	Start,
	End,
	/// 並びの始まり。`wrap-reverse` では反対側になる。
	FlexStart,
	FlexEnd,
	/// 揃える要素自身の、書字方向の始まり。
	SelfStart,
	SelfEnd,
	/// 画面の左。横の揃え方だけで使う。
	Left,
	/// 画面の右。
	Right,
	Center,
	Stretch,
	Baseline,
}

impl Align {
	/// 横の揃え方の左右を、親の書字方向の始まりか終わりに直す。
	pub fn across(self, rtl: bool) -> Self {
		match self {
			Self::Left if rtl => Self::End,
			Self::Right if rtl => Self::Start,
			Self::Left => Self::Start,
			Self::Right => Self::End,
			other => other,
		}
	}

	/// 並びの始まりを `Start`、終わりを `End` として、寄せる側を表し直す。
	/// `reverse` は逆向きに並べるか、`turned` は揃える要素の書字方向が親と反対か。
	/// 左右は、[`Self::across`] で先に直しておく。
	pub fn along(self, reverse: bool, turned: bool) -> Self {
		let side = match self {
			Self::SelfStart if turned => Self::End,
			Self::SelfEnd if turned => Self::Start,
			Self::SelfStart => Self::Start,
			Self::SelfEnd => Self::End,
			other => other,
		};

		match side {
			Self::Start if reverse => Self::End,
			Self::End if reverse => Self::Start,
			Self::FlexStart => Self::Start,
			Self::FlexEnd => Self::End,
			other => other,
		}
	}
}

/// 行の中での縦の揃え方。`vertical-align`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum VerticalAlign {
	#[default]
	Baseline,
	/// 基線から持ち上げる長さ。割合は行の高さが基準。
	Raise(Length),
	Sub,
	Super,
	Middle,
	TextTop,
	TextBottom,
	/// 行の上端。
	Top,
	/// 行の下端。
	Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
	Static,
	Relative,
	/// 端に達したら、親の中で画面に残る。
	Sticky,
	Absolute,
	Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
	Visible,
	/// 切り抜くだけで、スクロールする要素にはしない。もう一方の軸には影響しない。
	Clip,
	Hidden,
	Scroll,
}

/// `overscroll-behavior`。端に着いた後の余りを、外側の要素に渡すかを決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overscroll {
	Auto,
	/// 外側に渡さない。自分は端より先へ引ける。
	Contain,
	/// 外側に渡さず、自分も端より先へ引かない。
	None,
}

/// 子に継承する値。
#[derive(Debug, Clone, Default)]
pub struct InheritedStyle {
	/// 色と字形。`line_height` は `line_height_factor` から求めた値も含む。
	pub font: TextStyle,
	/// 文字の色を Oklab で混ぜる書き方で指定したか。
	pub wide_color: bool,
	/// 単位のない `line-height`。子は自分の文字の大きさに掛け直す。
	pub line_height_factor: Option<f32>,
	pub align: TextAlign,
	/// `direction: rtl`。flex と grid の子、行の端の向きを左右反対にする。
	pub rtl: bool,
	pub white_space: WhiteSpace,
	/// `tab-size`。OSの文字の大きさの倍率は掛けていない。
	pub tab_size: TabSize,
	/// `text-shadow`。手前から順に並べる。
	pub shadows: Vec<TextShade>,
	/// `text-transform`。元の文字は変えず、並べるときにだけ使う。
	pub transform: TextTransform,
	/// `text-underline-offset`。割合は文字の大きさが基準。`None` はフォントに任せる。
	pub underline_offset: Option<Length>,
	pub cursor: Option<Cursor>,
	pub hidden: bool,
	pub no_pointer: bool,
	/// `user-select`。`auto` は親の値に、`contain` は `text` に置き換えてある。
	pub select: UserSelect,
	pub vars: Vars,
	pub scale: TextScale,
	/// OSの文字サイズの倍率の上限。`None` は上限なし。0 は設定を反映せず、常に 1 倍。
	pub max_scale: Option<f32>,
	/// 選んだ範囲の背景の色。`None` は標準の色。
	pub selection_color: Option<Color>,
	/// `caret-color`。`None` は文字の色。
	pub caret_color: Option<Color>,
	/// 入力欄の案内の文字の色。`None` は文字の色を薄くする。
	pub placeholder_color: Option<Color>,
	/// `scrollbar-color` のつまみの色。`None` は標準の色。
	pub scrollbar_color: Option<Color>,
}

/// OSの文字サイズの設定。CSSの長さには影響させず、文字を並べるときにだけ掛ける。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextScale(f32);

impl Default for TextScale {
	/// 標準の大きさを返す。
	fn default() -> Self {
		Self(1.0)
	}
}

impl TextScale {
	/// ホストの値から作る。使えない値は標準の大きさにする。
	pub fn new(scale: f32) -> Self {
		if scale.is_finite() && scale > 0.0 {
			Self(scale)
		} else {
			Self::default()
		}
	}

	/// 標準を1とする倍率を返す。
	pub fn factor(self) -> f32 {
		self.0
	}
}

impl PartialEq for InheritedStyle {
	/// すべての値を比べる。変数は多くの要素で共有するので、同じ実体なら中身を比べない。
	fn eq(&self, other: &Self) -> bool {
		self.has_same_shape(other)
			&& self.font.color == other.font.color
			&& self.wide_color == other.wide_color
			&& self.underline_offset == other.underline_offset
			&& self.cursor == other.cursor
			&& self.hidden == other.hidden
			&& self.no_pointer == other.no_pointer
			&& self.select == other.select
			&& self.caret_color == other.caret_color
			&& self.placeholder_color == other.placeholder_color
			&& self.scrollbar_color == other.scrollbar_color
			&& (Rc::ptr_eq(&self.vars, &other.vars) || self.vars == other.vars)
	}
}

impl InheritedStyle {
	/// 色や操作の違いを除いて、文字の並びが同じになるかを返す。
	/// 値を足したときに見落とさないよう、すべての名前を書く。
	pub fn has_same_shape(&self, other: &Self) -> bool {
		let Self {
			font,
			line_height_factor,
			align,
			rtl,
			white_space,
			tab_size,
			scale,
			shadows,
			transform,
			// 線の値は `decorations` に含む。
			underline_offset: _,
			cursor: _,
			hidden: _,
			no_pointer: _,
			select: _,
			wide_color: _,
			vars: _,
			max_scale,
			selection_color,
			caret_color: _,
			placeholder_color: _,
			scrollbar_color: _,
		} = self;
		let TextStyle {
			family,
			size,
			weight,
			italic,
			line_height,
			letter_spacing,
			color: _,
			decorations,
			// 影は、並べるときに `shadows` から作る。
			shadows: _,
		} = font;

		*line_height_factor == other.line_height_factor
			&& *align == other.align
			&& *rtl == other.rtl
			&& *white_space == other.white_space
			&& *tab_size == other.tab_size
			&& *scale == other.scale
			&& *max_scale == other.max_scale
			&& *transform == other.transform
			&& *shadows == other.shadows
			// 影の色が文字の色に従うと、段落の持つ影も変わる。
			&& (font.color == other.font.color || !shadows.iter().any(|shade| shade.follows))
			// 段落は、部分ごとの選択の色を作るときに持つ。
			&& *selection_color == other.selection_color
			&& *family == other.font.family
			&& *size == other.font.size
			&& *weight == other.font.weight
			&& *italic == other.font.italic
			&& *line_height == other.font.line_height
			&& *letter_spacing == other.font.letter_spacing
			&& *decorations == other.font.decorations
	}

	/// 実際に描く文字の色を返す。隠した文字は、場所を残すために透明にする。
	pub fn visible_color(&self) -> Color {
		if self.hidden {
			Color::TRANSPARENT
		} else {
			self.font.color
		}
	}

	/// OSの設定と上限から、実際に掛ける倍率を返す。
	fn factor(&self) -> f32 {
		let scale = self.scale.factor();

		match self.max_scale {
			// 1 未満の OS の設定も反映しない。
			Some(0.0) => 1.0,
			Some(max) => scale.min(max),
			None => scale,
		}
	}

	/// この書式で始まる段落の、タブの揃え方を返す。
	pub fn tabs(&self) -> Tabs {
		Tabs {
			size: match self.tab_size {
				TabSize::Length(length) => TabSize::Length(length * self.factor()),
				size => size,
			},
			style: Some(self.scaled_font()),
		}
	}

	/// OSの設定を掛けた、実際に並べる文字の書式を返す。
	pub fn scaled_font(&self) -> TextStyle {
		let scale = self.factor();
		let mut font = self.font.clone();

		font.size *= scale;
		font.letter_spacing *= scale;
		font.line_height = font.line_height.map(|height| height * scale);

		for line in &mut font.decorations {
			line.thickness = line.thickness.map(|length| length * scale);
			line.offset = line.offset.map(|length| length * scale);
		}

		font.shadows = (self.shadows.iter())
			.map(|shade| shade.resolved(self))
			.map(|shadow| TextShadow {
				x: shadow.x * scale,
				y: shadow.y * scale,
				blur: shadow.blur * scale,
				color: shadow.color,
			})
			.collect();

		font
	}
}

/// 文字の選び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserSelect {
	#[default]
	Text,
	None,
	/// 一部だけは選べず、要素の文字をまとめて選ぶ。
	All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhiteSpace {
	#[default]
	Normal,
	NoWrap,
	Pre,
	PreWrap,
	PreLine,
}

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

/// `text-shadow` の影の1つ。`spread` は使わない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShade {
	pub shadow: Shadow,
	/// 影の色が、受け継いだ要素でも、その文字の色に従うか。
	pub follows: bool,
}

impl TextShade {
	/// 要素の文字の色を反映した影を返す。
	pub fn resolved(&self, text: &InheritedStyle) -> Shadow {
		match self.follows {
			true => Shadow {
				color: text.font.color,
				wide: text.wide_color,
				..self.shadow
			},
			false => self.shadow,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
	pub width: f32,
	pub offset: f32,
	pub color: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransformOp {
	/// 横、縦、奥行きの順。
	Translate(Length, Length, f32),
	Scale(f32, f32, f32),
	/// 画面の中での回転。
	Rotate(f32),
	/// 軸のまわりの回転。
	Turn([f32; 3], f32),
	Skew(f32, f32),
	Matrix(Transform),
	Space(Space),
	/// 視点までの距離の逆数。
	Perspective(f32),
	/// 種類の違う変形の間。大きさが決まってから、行列を分けて混ぜる。
	Mix(Rc<TransformMix>),
}

/// 1つずつ混ぜられない変形の並びと、進み具合。
#[derive(Debug, Clone, PartialEq)]
pub struct TransformMix {
	pub from: Vec<TransformOp>,
	pub to: Vec<TransformOp>,
	pub at: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectFit {
	Fill,
	Contain,
	Cover,
	None,
	ScaleDown,
}

/// 動きの指定。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Motion {
	pub transitions: Vec<Transition>,
	pub animations: Vec<AnimationSpec>,
	/// `!important` で決めたプロパティ。アニメーションでは変わらない。アニメーションがなければ空。
	pub important: Vec<Rc<str>>,
	/// プロパティごとに書かれた値。宣言をすべて反映した後に、上の2つにまとめる。
	lists: Option<Rc<MotionLists>>,
}

impl Motion {
	/// 書かれた一覧の写しを返す。なければCSSの初期値にする。
	pub(super) fn lists(&self) -> MotionLists {
		self.lists.as_deref().cloned().unwrap_or_default()
	}

	/// 書き換えられる一覧を返す。
	pub(super) fn lists_mut(&mut self) -> &mut MotionLists {
		Rc::make_mut(self.lists.get_or_insert_default())
	}

	/// 書かれた一覧を、動きごとの組にまとめる。
	pub(super) fn resolve(&mut self) {
		if let Some(lists) = &self.lists {
			self.transitions = lists.transition.build();
			self.animations = lists.animation.build();
		}
	}
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
	/// `all` はすべてのプロパティ。
	pub property: Rc<str>,
	pub timing: Timing,
}

/// 開始から終了までの時間と進み方。
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
	pub duration: f32,
	pub delay: f32,
	pub easing: Easing,
}

/// `steps()` で、値が跳ぶ場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jump {
	/// それぞれの段の始まり。
	Start,
	/// それぞれの段の終わり。
	End,
	/// 段の間だけ。始まりと終わりの値も1段ずつ見せる。
	None,
	/// 段の間と、始まりと終わりの両方。
	Both,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Easing {
	Linear,
	/// `linear()` の、入力の割合の順に並べた (入力, 出力) の点。
	Points(Rc<[(f32, f32)]>),
	/// 3次ベジエ曲線の2つの制御点。
	Bezier(f32, f32, f32, f32),
	/// 段数と、跳ぶ場所。
	Steps(u32, Jump),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimationSpec {
	pub name: Rc<str>,
	pub timing: Timing,
	/// `infinite` は無限大。
	pub iterations: f32,
	pub reverse: bool,
	pub alternate: bool,
	/// 始まる前に最初の状態を見せるか。
	pub fill_backwards: bool,
	/// 終わった後も最後の状態を保つか。
	pub fill_forwards: bool,
	pub paused: bool,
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

impl Style {
	/// 親から継承する値だけを持つスタイルを作る。
	pub fn inherit(parent: &Self) -> Self {
		Self {
			layout: LayoutStyle::default(),
			text: parent.text.clone(),
			paint: PaintStyle {
				text_line: TextLine {
					inherited: parent.text.font.decorations.len(),
					..TextLine::default()
				},
				..PaintStyle::default()
			},
			motion: Motion::default(),
		}
	}

	/// 文字の色を返す。
	pub fn color(&self) -> Color {
		self.text.font.color
	}

	/// 親から受け継いだ線の後に、この要素の線を並べ直す。線は、引いた要素の文字の色と大きさに従う。
	pub(super) fn update_decorations(&mut self) {
		let line = self.paint.text_line;
		let size = self.text.font.size;
		let places = [LinePlace::Under, LinePlace::Over, LinePlace::Through];
		let offset = self.text.underline_offset;
		let own = places.into_iter().zip(line.places);
		let own = own.filter(|(_, used)| *used).map(|(place, _)| Decoration {
			place,
			shape: line.shape,
			color: line.color,
			thickness: line.thickness.map(|length| length.resolve(size)),
			offset: offset.map(|length| length.resolve(size)),
		});
		let decorations = &mut self.text.font.decorations;

		decorations.truncate(line.inherited);
		decorations.extend(own);
	}

	/// 親の線を受け継ぐ形を決める。行に並べる箱と、並びから外した要素は受け継がない。
	pub(super) fn settle_decorations(&mut self, parent: &Self) {
		let layout = &self.layout;
		let color = self.text.font.color;
		let inherits =
			layout.outer != Outer::InlineBox && !layout.is_out_of_flow() && !layout.is_float();

		if !inherits {
			self.text.font.decorations.clear();
			self.paint.text_line.inherited = 0;
		}

		if parent.color() != color {
			let inherited = self.paint.text_line.inherited;

			for line in &mut self.text.font.decorations[..inherited] {
				line.color.get_or_insert(parent.color());
			}
		}

		self.update_decorations();
	}

	/// 書かれた値から、描く輪郭を求め直す。
	pub(super) fn update_outline(&mut self) {
		let width = self.paint.outline_line.used_width();

		self.paint.outline = (width > 0.0).then(|| Outline {
			width,
			offset: self.paint.outline_offset,
			color: self.paint.outline_color.unwrap_or(self.color()),
		});
	}

	/// はみ出した部分を隠すかを返す。
	pub fn clips(&self) -> bool {
		self.layout.clip_axes() != [false; 2]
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
	pub(super) fn set_border(&mut self, side: usize, change: impl FnOnce(&mut Line)) {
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

impl TransformOp {
	/// 平面の中だけの変形なら、要素の大きさから行列を求める。奥行きがあれば `None`。
	fn flat(&self, width: f32, height: f32) -> Option<Transform> {
		Some(match self {
			Self::Translate(x, y, 0.0) => Transform::translate(x.resolve(width), y.resolve(height)),
			Self::Scale(x, y, 1.0) => Transform::scale(*x, *y),
			Self::Rotate(angle) => Transform::rotate(*angle),
			Self::Skew(x, y) => Transform([1.0, y.tan(), x.tan(), 1.0, 0.0, 0.0]),
			Self::Matrix(matrix) => *matrix,
			Self::Mix(mix) => {
				let whole = |ops: &[Self]| {
					ops.iter().try_fold(Transform::IDENTITY, |total, op| {
						Some(total.then_inner(&op.flat(width, height)?))
					})
				};

				mix_matrix(&whole(&mix.from)?, &whole(&mix.to)?, mix.at)
			}
			_ => return None,
		})
	}

	/// 要素の大きさから、奥行きのある行列を求める。
	fn space(&self, width: f32, height: f32) -> Space {
		if let Some(flat) = self.flat(width, height) {
			return flat.into();
		}

		match self {
			Self::Translate(x, y, z) => Space::translate(x.resolve(width), y.resolve(height), *z),
			Self::Scale(x, y, z) => Space::scale(*x, *y, *z),
			Self::Turn(axis, angle) => Space::rotate(*axis, *angle),
			Self::Space(space) => *space,
			Self::Perspective(strength) => Space::perspective(*strength),
			Self::Mix(mix) => {
				let whole = |ops: &[Self]| {
					ops.iter().fold(Space::IDENTITY, |total, op| {
						total.then_inner(&op.space(width, height))
					})
				};

				mix_space(&whole(&mix.from), &whole(&mix.to), mix.at)
			}
			// 平面の中だけの変形は、上で返している。
			Self::Rotate(_) | Self::Skew(..) | Self::Matrix(_) => Space::IDENTITY,
		}
	}
}

impl PaintStyle {
	/// 書かれた変形を、外側から順に返す。
	fn transforms(&self) -> impl Iterator<Item = &TransformOp> {
		[&self.translate, &self.rotate, &self.scale, &self.transform]
			.into_iter()
			.flatten()
	}

	/// 変形の指定があるかを返す。
	pub fn has_transform(&self) -> bool {
		self.transforms().next().is_some()
	}

	/// 中の `position: fixed` を、画面でなくこの要素に固定するかを返す。
	pub fn holds_fixed(&self) -> bool {
		self.has_transform()
			|| !self.filter.is_empty()
			|| !self.backdrop_filter.is_empty()
			|| self.perspective.is_some()
			|| self.keeps_depth
	}

	/// 平面の中だけの変形なら、要素の左上を原点とする座標で返す。奥行きがあれば `None`。
	pub fn flat_matrix(&self, width: f32, height: f32) -> Option<Transform> {
		let origin = Point {
			x: self.origin[0].resolve(width),
			y: self.origin[1].resolve(height),
		};
		let start = Transform::translate(origin.x, origin.y);
		let whole = self.transforms().try_fold(start, |total, op| {
			Some(total.then_inner(&op.flat(width, height)?))
		})?;

		Some(whole.then_inner(&Transform::translate(-origin.x, -origin.y)))
	}

	/// 大きさが決まった要素の変形を、要素の左上を原点とする空間で返す。
	pub fn space(&self, width: f32, height: f32) -> Space {
		if let Some(flat) = self.flat_matrix(width, height) {
			return flat.into();
		}

		(self.transforms())
			.fold(Space::IDENTITY, |total, op| {
				total.then_inner(&op.space(width, height))
			})
			.around(
				self.origin[0].resolve(width),
				self.origin[1].resolve(height),
				self.origin_depth,
			)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 値の同じスタイルは同じ領域を共有し、違うスタイルは別の領域になる。
	#[test]
	fn equal_styles_share_one_allocation() {
		let mut recent = RecentStyles::default();
		let mut wide = Style::default();

		wide.layout.grow = 2.0;
		let first = recent.share(Style::default());
		let second = recent.share(Style::default());
		let other = recent.share(wide.clone());

		assert!(Rc::ptr_eq(&first, &second));
		assert!(!Rc::ptr_eq(&first, &other));
		assert_eq!(*other, wide);
	}

	/// 覚える数を超えて古いものを忘れても、返す値は正しい。
	#[test]
	fn forgotten_styles_are_still_correct() {
		let mut recent = RecentStyles::default();

		for grow in 0..RECENT_STYLES * 2 {
			let mut style = Style::default();

			style.layout.grow = grow as f32;
			assert_eq!(*recent.share(style.clone()), style);
		}

		assert_eq!(recent.styles.len(), RECENT_STYLES);
		assert_eq!(*recent.share(Style::default()), Style::default());
	}

	/// 初期値は、呼ぶたびに確保しない。
	#[test]
	fn initial_style_is_shared() {
		assert!(Rc::ptr_eq(&Style::initial(), &Style::initial()));
		assert_eq!(*Style::initial(), Style::default());
	}
}
