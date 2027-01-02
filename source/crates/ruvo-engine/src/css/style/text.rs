//! 文字と操作に関する継承値。文字の計測と描画には設定に応じた倍率を反映する。

use std::rc::Rc;

use ruvo_platform::{Color, Cursor, TabSize, Tabs, TextAlign, TextShadow, TextStyle};

use super::paint::Shadow;
use crate::css::token::Vars;
use crate::css::value::Length;
use crate::text_transform::TextTransform;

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
			tabular_nums,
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
			&& *tabular_nums == other.font.tabular_nums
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
