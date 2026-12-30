//! 配置した段落の描画命令、キャレット、選択範囲を求める。

use std::ops::Range;
use std::rc::Rc;

use ruvo_platform::{
	BoxPart, Command, DecoratedText, Decoration, LinePlace, Paragraph, Point, Rect, ShadowCaster,
	Size, TextLayout, TextPosition, TextRun, TextStep, TextStyle, has_color_glyphs,
};
use unicode_segmentation::UnicodeSegmentation;

use super::boxes::{innermost, parts};
use super::lines::{Line, Run};
use super::measure::{CachedMeasure, Measure};

/// 右から左へ書く文字を、周りから切り離して描くための制御文字。幅はない。
const RIGHT_TO_LEFT_ISOLATE: char = '\u{2067}';
const POP_ISOLATE: char = '\u{2069}';
/// 描画には現れない、左から右へ書く印。
const LEFT_TO_RIGHT_MARK: char = '\u{200e}';

/// 配置済みの段落。位置を問われたときだけ、文字の途中までの幅を測る。
pub(super) struct BrowserLayout<M> {
	pub text: String,
	pub paragraph: Paragraph,
	pub lines: Vec<Line>,
	pub measure: Rc<CachedMeasure<M>>,
}

impl<M: Measure> BrowserLayout<M> {
	/// まとまりの書式を返す。まとまりは必ずスパンから作られる。
	fn style(&self, run: &Run) -> &TextStyle {
		&self.paragraph.spans[run.span].style
	}

	/// 行の中で、位置を含むまとまりの番号を返す。行末の消した空白の中なら `None`。
	///
	/// 書く向きが変わる境目では、`before` なら前の文字の側、そうでなければ次の文字の側にする。
	pub fn run_at(&self, line: &Line, offset: usize, before: bool) -> Option<usize> {
		let index =
			(line.runs.iter()).position(|run| run.edge.is_none() && offset <= run.range.end)?;
		let run = &line.runs[index];
		let is_next = |next: &Run| {
			next.range.start == offset && !next.range.is_empty() && next.is_rtl() != run.is_rtl()
		};

		if !before && line.runs.get(index + 1).is_some_and(is_next) {
			return Some(index + 1);
		}

		Some(index)
	}

	/// まとまりの中の文字の位置を、段落の左端からの距離に直す。
	fn x_in_run(&self, run: &Run, offset: usize) -> f32 {
		let read = if offset <= run.range.start {
			0.0
		} else if offset >= run.range.end {
			run.width
		} else {
			let before = &self.text[run.range.start..offset];

			self.measure.width_once(self.style(run), before)
		};

		if run.is_rtl() {
			run.x + run.width - read
		} else {
			run.x + read
		}
	}

	/// 行の中の文字の位置を、段落の左端からの距離に直す。
	fn x_in_line(&self, line: &Line, offset: usize, before: bool) -> f32 {
		match self.run_at(line, offset, before) {
			Some(index) => self.x_in_run(&line.runs[index], offset),
			None if line.is_rtl() => line.x,
			None => line.x + line.width,
		}
	}

	/// 文字の位置がある行の番号を返す。行の境目の位置は次の行に属する。
	pub fn line_of(&self, offset: usize) -> usize {
		let index = self
			.lines
			.partition_point(|line| line.full_range.end <= offset);

		index.min(self.lines.len() - 1)
	}

	/// 文字の途中や範囲外を指す位置を、その手前の境界に直す。
	fn floor(&self, position: TextPosition) -> TextPosition {
		TextPosition {
			offset: floor_boundary(&self.text, position.offset),
			..position
		}
	}

	/// 縦の位置にある行の番号を返す。範囲の外では、最も近い行にする。
	fn line_at(&self, y: f32) -> usize {
		let index = self
			.lines
			.partition_point(|line| line.top + line.height <= y);

		index.min(self.lines.len() - 1)
	}

	/// 行の末尾が、折り返しだけで次の行の先頭と同じ位置になるかを返す。改行文字や、消した空白が
	/// 間にある行では、末尾と次の行の先頭が別の位置になる。
	pub fn shares_end(&self, index: usize) -> bool {
		let line = &self.lines[index];

		index + 1 < self.lines.len() && line.range.end == line.full_range.end
	}

	/// 位置がある行の番号を返す。折り返した所では、指定した側の行にする。
	pub fn line_of_position(&self, position: TextPosition) -> usize {
		let index = self.line_of(position.offset);
		let is_previous_end = position.line_end
			&& index > 0
			&& self.lines[index].full_range.start == position.offset
			&& self.shares_end(index - 1);

		if is_previous_end { index - 1 } else { index }
	}

	/// 点に最も近い文字の境界を、行の番号と、その境界があるまとまりと共に返す。
	/// 文字のない行では、まとまりがない。
	fn hit(&self, point: Point) -> (usize, usize, Option<&Run>) {
		let index = self.line_at(point.y);
		let line = &self.lines[index];
		// 点より右で終わるもののうち、最も左にあるまとまりを選ぶ。
		let found = (line.runs.iter())
			.filter(|run| point.x < run.x + run.width)
			.min_by(|left, right| left.x.total_cmp(&right.x));
		// 右の外を指したときは、見た目で右端にあるまとまりを使う。
		let rightmost = || (line.runs.iter()).max_by(|left, right| left.x.total_cmp(&right.x));
		let Some(run) = found.or_else(rightmost) else {
			return (index, line.range.end, None);
		};

		(index, self.offset_in_run(run, point.x), Some(run))
	}

	/// まとまりの中で、横の位置に最も近い文字の境界を返す。
	fn offset_in_run(&self, run: &Run, x: f32) -> usize {
		// まとまりを読み始める側からの距離で比べる。
		let target = if run.is_rtl() {
			run.x + run.width - x
		} else {
			x - run.x
		};
		let text = &self.text[run.range.clone()];
		let mut ends: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();

		ends.push(text.len());
		let read = |end: usize| match end == text.len() {
			// タブの幅は、文字からは測れない。
			true => run.width,
			false => self.measure.width_once(self.style(run), &text[..end]),
		};
		let after = ends.partition_point(|&end| read(end) <= target);
		let next = ends[after.min(ends.len() - 1)];
		let previous = ends[after.saturating_sub(1)];
		let nearest = if target - read(previous) < read(next) - target {
			previous
		} else {
			next
		};

		run.range.start + nearest
	}

	/// 行の中で選択した部分を、見た目で続いている範囲ごとに返す。
	fn selection_in_line(&self, line: &Line, range: &Range<usize>) -> Vec<Rect> {
		let start = range.start.clamp(line.range.start, line.range.end);
		let end = range.end.clamp(line.range.start, line.range.end);

		if !line.is_rtl() && !line.runs.iter().any(Run::is_rtl) {
			let left = self.x_in_line(line, start, false);
			let right = self.x_in_line(line, end, true);

			return vec![Rect::new(
				left,
				line.top,
				(right - left).max(0.0),
				line.height,
			)];
		}

		(line.runs.iter())
			.filter(|run| start < run.range.end && end > run.range.start)
			.map(|run| {
				let from = self.x_in_run(run, start);
				let to = self.x_in_run(run, end);
				// 次の文字まで選んでいるときは、両端揃えで空けた幅も塗る。
				let gap = if end > run.range.end { run.gap } else { 0.0 };
				let left = from.min(to) - if run.is_rtl() { gap } else { 0.0 };

				Rect::new(left, line.top, (to - from).abs() + gap, line.height)
			})
			.collect()
	}
}

impl<M: Measure> TextLayout for BrowserLayout<M> {
	/// 最も長い行の幅と、全行の高さを返す。
	fn size(&self) -> Size {
		let width = self.lines.iter().map(|line| line.width).fold(0.0, f32::max);
		// 浮動要素を避けた段落では、行の間が空くことがある。
		let height = (self.lines.last()).map_or(0.0, |line| line.top + line.height);

		Size { width, height }
	}

	/// 1行目の基線を返す。
	fn baseline(&self) -> f32 {
		self.lines[0].baseline
	}

	/// 文字列のままの描画命令を加える。
	fn draw(&self, origin: Point, commands: &mut Vec<Command>) {
		let has_shadows = (self.paragraph.spans.iter()).any(|span| !span.style.shadows.is_empty());
		let mut caster = ShadowCaster::new(has_shadows && has_color_glyphs(&self.text));

		for line in &self.lines {
			for run in line.runs.iter().filter(|run| run.edge.is_none()) {
				let style = self.style(run);
				let owner = innermost(&self.paragraph, &run.range);
				let start = Point {
					x: origin.x + run.x,
					y: origin.y + line.baseline - owner.map_or(0.0, |owner| line.raises[owner]),
				};
				let decorated = DecoratedText {
					start,
					width: run.width + run.gap,
					color: style.color,
					ascent: self.measure.metrics(style).ascent,
					underline: (style.size * 0.1, style.size / 16.0),
					strike: (style.size * 0.3, style.size / 16.0),
				};
				let is_front = |line: &&Decoration| line.place == LinePlace::Through;
				let text = run.replacement.unwrap_or(&self.text[run.range.clone()]);
				// まとまりだけを渡すので、かっこや空白の向きが周りの文字で変わらないようにする。
				// 末尾の印がないと、端の空白が行末の空白とみなされ、反対側に描かれる。
				let text = if run.is_rtl() {
					format!("{RIGHT_TO_LEFT_ISOLATE}{text}{POP_ISOLATE}{LEFT_TO_RIGHT_MARK}")
				} else {
					text.to_owned()
				};

				caster.follow(&style.shadows, commands);

				for line in style.decorations.iter().filter(|line| !is_front(line)) {
					decorated.draw(line, commands);
				}

				commands.push(Command::Text(TextRun {
					text,
					style: style.clone(),
					origin: start,
				}));

				// 取り消し線は、文字の手前に引く。
				for line in style.decorations.iter().filter(is_front) {
					decorated.draw(line, commands);
				}
			}
		}

		caster.finish(commands);
	}

	/// 幅0の矩形を返す。
	fn caret(&self, offset: usize) -> Rect {
		self.caret_at(TextPosition {
			offset,
			line_end: false,
		})
	}

	/// 折り返した位置では、指定した側の行にあるキャレットの矩形を返す。
	fn caret_at(&self, position: TextPosition) -> Rect {
		let position = self.floor(position);
		let line = &self.lines[self.line_of_position(position)];
		let x = self.x_in_line(line, position.offset, position.line_end);

		Rect::new(x, line.top, 0.0, line.height)
	}

	/// 行を縦の位置で選び、その中で最も近い文字の境界を返す。
	fn offset_at(&self, point: Point) -> usize {
		self.hit(point).1
	}

	/// 点に最も近い文字の境界を、どちらの行かも含めて返す。
	fn position_at(&self, point: Point) -> TextPosition {
		let (index, offset, run) = self.hit(point);
		let is_line_end = self.shares_end(index) && offset == self.lines[index].range.end;
		let line = &self.lines[index];
		// 向きの変わる境目は2か所に見えるので、指した側を伝える。
		let is_run_end = run.is_some_and(|run| offset == run.range.end)
			&& self.run_at(line, offset, true) != self.run_at(line, offset, false);

		TextPosition {
			offset,
			line_end: is_line_end || is_run_end,
		}
	}

	/// 見た目の左右か、行の端へ動かす。
	fn step(&self, from: TextPosition, step: TextStep) -> Option<TextPosition> {
		Some(self.moved(self.floor(from), step))
	}

	/// 行ごとに、選択した部分を覆う矩形を返す。
	fn selection(&self, range: Range<usize>) -> Vec<Rect> {
		let start = floor_boundary(&self.text, range.start);
		let end = floor_boundary(&self.text, range.end);

		(self.lines.iter())
			.filter(|line| start < line.full_range.end && end > line.full_range.start)
			.flat_map(|line| self.selection_in_line(line, &(start..end)))
			.filter(|rect| rect.width > 0.0)
			.collect()
	}

	/// 文中の要素の位置を返す。
	fn boxes(&self) -> Vec<BoxPart> {
		parts(&self.measure, &self.paragraph, &self.lines)
	}
}

/// 文字の途中や範囲外の位置を、その手前の境界に直す。
fn floor_boundary(text: &str, offset: usize) -> usize {
	let mut offset = offset.min(text.len());

	while !text.is_char_boundary(offset) {
		offset -= 1;
	}

	offset
}
