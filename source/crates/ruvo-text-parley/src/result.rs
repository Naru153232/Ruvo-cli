//! 配置が済んだ文字の計測と、描画命令への変換。

use std::ops::Range;

use parley::{
	Affinity, BoundingBox, Cursor, GlyphRun, Layout, Line, PositionedLayoutItem, Selection,
};
use ruvo_platform::{
	BoxPart, Color, Command, DecoratedText, Decoration, FontData, Glyph, GlyphRun as Glyphs,
	InlineBox, LinePlace, Point, Rect, ShadowCaster, Size, TextLayout, TextPosition, TextShadow,
	TextStep,
};

use crate::inline::Inserts;

/// 幅に収まらない行の末尾に置く省略記号。
pub const ELLIPSIS: &str = "…";

/// 1行の末尾を省略記号に置き換えた所。
pub struct Cut {
	/// 元の文字列での、隠した範囲。
	pub hidden: Range<usize>,
}

/// 元の文字列の位置を、省略した文字列の位置に直す。隠した文字は、省略記号の後にあるとみなす。
pub fn shown(cuts: &[Cut], offset: usize) -> usize {
	let mut shown = offset;

	for Cut { hidden } in cuts {
		if offset <= hidden.start {
			break;
		}

		shown = shown - (offset.min(hidden.end) - hidden.start) + ELLIPSIS.len();
	}

	shown
}

/// 文中の要素の余白を挟んだ配置。
pub struct Arranged {
	pub layout: Layout<Color>,
	pub inserts: Inserts,
	/// 書式の番号ごとの、直接囲む文中の要素。文中の要素がない段落では空。
	pub owners: Box<[Option<usize>]>,
	/// 書式の番号ごとの飾り線。最後に線がある書式まで持つ。
	pub lines: Box<[Box<[Decoration]>]>,
	/// 影のある書式だけの、番号と影。番号の順に並べる。
	pub shadows: Box<[(usize, Box<[TextShadow]>)]>,
	/// 影のある段落が、絵文字を含みうるか。
	pub colored: bool,
	pub boxes: Box<[InlineBox]>,
}

impl Arranged {
	/// 行の、元の文字列での範囲を返す。
	pub fn range(&self, line: &Line<'_, Color>) -> Range<usize> {
		let range = line.text_range();

		self.inserts.original(range.start)..self.inserts.original(range.end)
	}

	/// 行の文字ごとの、元の文字列での始まりと幅を、読む順に返す。文中の要素の余白も含む。
	pub fn advances(&self, line: &Line<'_, Color>) -> Vec<(usize, f32)> {
		let clusters = line.runs().flat_map(|run| run.clusters());
		let mut advances: Vec<_> = clusters
			.map(|cluster| (cluster.text_range().start, cluster.advance()))
			.collect();

		// 書く向きの混ざった行は、見た目の順に並んでいる。
		advances.sort_by_key(|(start, _)| *start);
		advances
			.into_iter()
			.map(|(start, advance)| (self.inserts.original(start), advance))
			.collect()
	}

	/// 書式の番号の文字に付ける影を返す。
	fn shadows_of(&self, style: usize) -> &[TextShadow] {
		let found = self
			.shadows
			.binary_search_by_key(&style, |(index, _)| *index);

		match found {
			Ok(at) => &self.shadows[at].1,
			Err(_) => &[],
		}
	}

	/// 文中の要素が、外側の要素の中にあるかを返す。自分自身も含む。
	fn is_inside(&self, mut inner: usize, outer: usize) -> bool {
		while inner > outer {
			match self.boxes[inner].parent {
				Some(parent) => inner = parent,
				None => return false,
			}
		}

		inner == outer
	}

	/// 1行の中で、文中の要素が占める範囲を返す。行に入っていなければ `None`。
	fn part(&self, line: &Line<'_, Color>, index: usize) -> Option<Rect> {
		let mut left = f32::INFINITY;
		let mut right = f32::NEG_INFINITY;
		// 要素自身の文字の、基線の位置と上下の長さ。なければ、中の要素の文字のもの。
		let mut own = None;
		let mut inner = None;
		let mut baseline = None;

		for item in line.items() {
			let (x, width) = match &item {
				PositionedLayoutItem::GlyphRun(run) => {
					let owner = self.owners[usize::from(run.style_index())];
					let Some(owner) = owner.filter(|owner| self.is_inside(*owner, index)) else {
						continue;
					};
					let metrics = run.span_metrics();
					let height = Some((run.baseline(), metrics.ascent, metrics.descent));

					match owner == index {
						true => own = own.or(height),
						false => inner = inner.or(height),
					}

					(run.offset(), run.advance())
				}
				PositionedLayoutItem::InlineBox(spacer) => {
					if !self.is_inside(spacer.id as usize, index) {
						continue;
					}

					if spacer.id as usize == index {
						baseline = Some(spacer.y);
					}

					(spacer.x, spacer.width)
				}
			};

			left = left.min(x);
			right = right.max(x + width);
		}

		let (found, ascent, descent) = own.or(inner)?;
		let baseline = baseline.filter(|_| own.is_none()).unwrap_or(found);

		Some(Rect::new(
			left,
			baseline - ascent,
			right - left,
			ascent + descent,
		))
	}
}

/// 配置の結果。
pub struct ParleyLayout {
	arranged: Arranged,
	/// 省略した所を、前から順に持つ。配置した文字列は、その分だけ元の文字列と違う。
	cuts: Box<[Cut]>,
	/// 行の間に空きがあるときの、最後の行の下端。
	pub bottom: Option<f32>,
}

impl ParleyLayout {
	/// 行に分け終えた配置から作る。
	pub fn new(arranged: Arranged, cuts: Vec<Cut>) -> Self {
		Self {
			arranged,
			cuts: cuts.into_boxed_slice(),
			bottom: None,
		}
	}

	/// 元の文字列の位置を、配置した文字列の位置に直す。文中の要素の余白がある所では、その後にする。
	fn shown(&self, offset: usize) -> usize {
		self.arranged.inserts.after(shown(&self.cuts, offset))
	}

	/// 配置した文字列の位置を、元の文字列の位置に直す。省略記号の後は、隠した範囲の終わりにする。
	fn original(&self, shown: usize) -> usize {
		let mut original = self.arranged.inserts.original(shown);

		for Cut { hidden } in &self.cuts {
			if original <= hidden.start {
				break;
			}

			original = (original + hidden.len())
				.saturating_sub(ELLIPSIS.len())
				.max(hidden.end);
		}

		original
	}

	/// 位置を Parley のカーソルにする。
	fn cursor(&self, position: TextPosition) -> Cursor {
		let affinity = match position.line_end {
			true => Affinity::Upstream,
			false => Affinity::Downstream,
		};

		Cursor::from_byte_index(&self.arranged.layout, self.shown(position.offset), affinity)
	}

	/// カーソルを1回動かす。
	fn moved(&self, cursor: Cursor, step: TextStep) -> Cursor {
		let selection = Selection::new(cursor, cursor);

		match step {
			TextStep::Left => cursor.previous_visual(&self.arranged.layout),
			TextStep::Right => cursor.next_visual(&self.arranged.layout),
			TextStep::WordLeft => cursor.previous_visual_word(&self.arranged.layout),
			TextStep::WordRight => cursor.next_visual_word(&self.arranged.layout),
			TextStep::LineStart => selection.line_start(&self.arranged.layout, false).focus(),
			TextStep::LineEnd => selection.line_end(&self.arranged.layout, false).focus(),
		}
	}
}

/// 行の範囲から、末尾の改行文字を除いた終わりを返す。
pub fn visible_end(text: &str, range: Range<usize>) -> usize {
	let is_newline = |character| {
		matches!(
			character,
			'\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
		)
	};

	range.start + text[range].trim_end_matches(is_newline).len()
}

/// Parleyの矩形を変換する。
fn rect(area: BoundingBox) -> Rect {
	Rect::new(
		area.x0 as f32,
		area.y0 as f32,
		(area.x1 - area.x0) as f32,
		(area.y1 - area.y0) as f32,
	)
}

/// 同じ書式の字形の並びと、飾り線を描く。
fn draw_run(
	run: &GlyphRun<'_, Color>,
	lines: &[Decoration],
	origin: Point,
	commands: &mut Vec<Command>,
) {
	let style = run.style();
	let shaped = run.run();
	let metrics = shaped.font_metrics();
	let text = DecoratedText {
		start: Point {
			x: origin.x + run.offset(),
			y: origin.y + run.baseline(),
		},
		width: run.advance(),
		color: style.brush,
		ascent: metrics.ascent,
		underline: (-metrics.underline_offset, metrics.underline_size),
		strike: (metrics.strikethrough_offset, metrics.strikethrough_size),
	};
	let is_front = |line: &&Decoration| line.place == LinePlace::Through;

	for line in lines.iter().filter(|line| !is_front(line)) {
		text.draw(line, commands);
	}

	let font = shaped.font();
	let (bytes, id) = font.data.clone().into_raw_parts();
	let synthesis = shaped.synthesis();
	let coords = shaped
		.normalized_coords()
		.iter()
		.map(|coord| coord.to_bits());
	let glyphs = run.positioned_glyphs().map(|glyph| Glyph {
		id: glyph.id,
		x: origin.x + glyph.x,
		y: origin.y + glyph.y,
	});

	commands.push(Command::Glyphs(Glyphs {
		font: FontData {
			id,
			index: font.index,
			bytes,
		},
		font_size: shaped.font_size(),
		color: style.brush,
		coords: coords.collect(),
		skew: synthesis.skew().unwrap_or(0.0),
		embolden: synthesis.embolden(),
		glyphs: glyphs.collect(),
	}));

	// 取り消し線は、文字の手前に引く。
	for line in lines.iter().filter(is_front) {
		text.draw(line, commands);
	}
}

impl TextLayout for ParleyLayout {
	/// 末尾の空白を除いた幅と、全行の高さを返す。
	fn size(&self) -> Size {
		Size {
			width: self.arranged.layout.width(),
			height: (self.bottom).unwrap_or_else(|| self.arranged.layout.height()),
		}
	}

	/// 1行目の基線を返す。
	fn baseline(&self) -> f32 {
		self.arranged.layout.first_baseline().unwrap_or(0.0)
	}

	/// 字形と下線を描く。
	fn draw(&self, origin: Point, commands: &mut Vec<Command>) {
		let mut caster = ShadowCaster::new(self.arranged.colored);

		for line in self.arranged.layout.lines() {
			for item in line.items() {
				if let PositionedLayoutItem::GlyphRun(run) = item {
					let style = usize::from(run.style_index());

					let lines = self.arranged.lines.get(style).map_or(&[][..], Box::as_ref);

					caster.follow(self.arranged.shadows_of(style), commands);
					draw_run(&run, lines, origin, commands);
				}
			}
		}

		caster.finish(commands);
	}

	/// キャレットの矩形を返す。
	fn caret(&self, offset: usize) -> Rect {
		let cursor = Cursor::from_byte_index(
			&self.arranged.layout,
			self.shown(offset),
			Affinity::Downstream,
		);

		rect(cursor.geometry(&self.arranged.layout, 0.0))
	}

	/// 点に近い境界を返す。
	fn offset_at(&self, point: Point) -> usize {
		self.original(Cursor::from_point(&self.arranged.layout, point.x, point.y).index())
	}

	/// 折り返した位置では、指定した側の行にあるキャレットの矩形を返す。
	fn caret_at(&self, position: TextPosition) -> Rect {
		rect(self.cursor(position).geometry(&self.arranged.layout, 0.0))
	}

	/// 点に近い境界を、どちらの行かも含めて返す。
	fn position_at(&self, point: Point) -> TextPosition {
		let cursor = Cursor::from_point(&self.arranged.layout, point.x, point.y);

		TextPosition {
			offset: self.offset_at(point),
			line_end: cursor.affinity() == Affinity::Upstream,
		}
	}

	/// 見た目の左右か、行の端へ動かす。
	fn step(&self, from: TextPosition, step: TextStep) -> Option<TextPosition> {
		let mut cursor = self.cursor(from);
		let mut moved = self.moved(cursor, step);

		// 余白に挟んだ文字は、元の文字列にないので、続けて越える。
		while matches!(step, TextStep::Left | TextStep::Right)
			&& self.original(moved.index()) == from.offset
			&& moved != cursor
		{
			cursor = moved;
			moved = self.moved(cursor, step);
		}

		Some(TextPosition {
			offset: self.original(moved.index()),
			line_end: moved.affinity() == Affinity::Upstream,
		})
	}

	/// 範囲を覆う矩形を行ごとに返す。
	fn selection(&self, range: Range<usize>) -> Vec<Rect> {
		let cursor =
			|index| Cursor::from_byte_index(&self.arranged.layout, index, Affinity::Downstream);
		let end = shown(&self.cuts, range.end);
		let selection = Selection::new(
			cursor(self.shown(range.start)),
			// 選んだ文字の後の余白は含めない。
			cursor(self.arranged.inserts.before(end)),
		);
		let parts = selection.geometry(&self.arranged.layout).into_iter();

		parts.map(|(area, _)| rect(area)).collect()
	}

	/// 文中の要素の位置を返す。
	fn boxes(&self) -> Vec<BoxPart> {
		let arranged = &self.arranged;
		let mut parts = Vec::new();

		for index in 0..arranged.boxes.len() {
			let first = parts.len();
			let lines = arranged.layout.lines();

			parts.extend(lines.filter_map(|line| {
				Some(BoxPart {
					index,
					rect: arranged.part(&line, index)?,
					starts: false,
					ends: false,
				})
			}));

			if let [part, ..] = &mut parts[first..] {
				part.starts = true;
			}

			if let [.., part] = &mut parts[first..] {
				part.ends = true;
			}
		}

		parts
	}
}
