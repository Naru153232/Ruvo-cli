//! 計算済みのスタイル。長さはピクセルと割合になり、変数と単位は残っていない。

use std::rc::Rc;

use ruvo_platform::{Color, Decoration, LinePlace};

mod layout;
mod motion;
mod paint;
mod placement;
mod text;
mod transform;

pub use layout::{LayoutStyle, Line, LineKind};
pub use motion::{AnimationSpec, Easing, Jump, Motion, Timing, Transition};
pub use paint::{ObjectFit, Outline, PaintStyle, Shadow, TextLine};
pub use placement::{
	Align, Clear, ContainerType, Direction, Display, Float, Justify, Outer, Overflow, Overscroll,
	Position, VerticalAlign, Wrap,
};
pub use text::{InheritedStyle, TextScale, TextShade, UserSelect, WhiteSpace};
pub use transform::{TransformMix, TransformOp};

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

#[cfg(test)]
mod tests;
