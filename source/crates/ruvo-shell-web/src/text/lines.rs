//! 段落を行に分け、各行の文字の位置を決める。

use std::ops::Range;

use ruvo_platform::{Paragraph, TextAlign, TextStyle};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

use super::bidi::{Directions, is_right_to_left, visual_order};
use super::boxes::{Extent, innermost, line_box, place};
use super::measure::{CachedMeasure, Measure};

const ELLIPSIS: &str = "…";
/// 計測の誤差で、測ったとおりの幅に収まらなくなるのを防ぐ。
pub(super) const TOLERANCE: f32 = 0.01;

/// 続けて描く、書式が同じ文字の並び。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Run {
	pub span: usize,
	/// 段落全体の文字列での範囲。
	pub range: Range<usize>,
	/// 段落の左端からの位置。
	pub x: f32,
	pub width: f32,
	/// 両端揃えで、このまとまりの後に空けた幅。
	pub gap: f32,
	/// 書く向きの深さ。奇数なら右から左へ書く。
	pub level: u8,
	/// 元の文字列の代わりに描く文字。省略記号だけに使う。
	pub replacement: Option<&'static str>,
	/// 文中の要素の余白なら、その要素の番号。文字は持たない。
	pub edge: Option<usize>,
}

impl Run {
	/// 右から左へ書くかを返す。
	pub fn is_rtl(&self) -> bool {
		is_right_to_left(self.level)
	}
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Line {
	/// 改行文字と、折り返しで消える行末の空白を含まない範囲。
	pub range: Range<usize>,
	/// 次の行の始まりまでを含む範囲。
	pub full_range: Range<usize>,
	/// 文字の順に並ぶ。見た目の順は `x` で決まる。
	pub runs: Vec<Run>,
	/// 段落の向きの深さ。奇数なら右から左へ読む。
	pub level: u8,
	pub x: f32,
	pub width: f32,
	pub top: f32,
	pub height: f32,
	/// 段落の上端からの基線の位置。
	pub baseline: f32,
	/// 文中の要素ごとの、基線を持ち上げる長さ。
	pub raises: Vec<f32>,
}

impl Line {
	/// 右から左へ読む行かを返す。
	pub fn is_rtl(&self) -> bool {
		is_right_to_left(self.level)
	}
}

/// 段落の文字列と、各スパンが占める範囲。
pub(super) struct Source<'a> {
	pub text: String,
	pub spans: Vec<Range<usize>>,
	pub paragraph: &'a Paragraph,
	fallback: TextStyle,
	directions: Option<Directions>,
}

impl<'a> Source<'a> {
	/// スパンをつなぐ。
	pub fn new(paragraph: &'a Paragraph) -> Self {
		let mut text = String::new();
		let mut spans = Vec::with_capacity(paragraph.spans.len());

		for span in &paragraph.spans {
			let start = text.len();

			text.push_str(&span.text);
			spans.push(start..text.len());
		}

		Self {
			directions: Directions::new(&text, paragraph.rtl),
			text,
			spans,
			paragraph,
			fallback: TextStyle::default(),
		}
	}

	/// スパンの書式を返す。スパンのない段落では初期値を返す。
	fn style(&self, span: usize) -> &TextStyle {
		let span = self.paragraph.spans.get(span);

		span.map_or(&self.fallback, |span| &span.style)
	}

	/// 範囲を、書式が同じ部分に分ける。
	fn pieces(&self, range: Range<usize>) -> impl Iterator<Item = (usize, Range<usize>)> + '_ {
		self.spans
			.iter()
			.enumerate()
			.filter_map(move |(index, span)| {
				let start = span.start.max(range.start);
				let end = span.end.min(range.end);

				(start < end).then_some((index, start..end))
			})
	}

	/// 位置を含む段落の、書く向きの深さを返す。
	fn level(&self, offset: usize) -> u8 {
		(self.directions.as_ref()).map_or(0, |directions| directions.base(offset))
	}

	/// 範囲の始まりにある、文中の要素の始まりの余白を、外側から順に返す。
	fn openings(&self, start: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
		(self.paragraph.boxes.iter().enumerate())
			.filter(move |(_, item)| item.range.start == start && !item.range.is_empty())
			.filter(|(_, item)| item.before != 0.0)
			.map(|(index, item)| (index, item.before))
	}

	/// 範囲の終わりにある、文中の要素の終わりの余白を、内側から順に返す。`skipped` は、範囲の後に
	/// 続く、行の終わりで消した空白の終わり。
	fn closings(&self, end: usize, skipped: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
		(self.paragraph.boxes.iter().enumerate().rev())
			.filter(move |(_, item)| (end..=skipped).contains(&item.range.end))
			.filter(|(_, item)| item.after != 0.0 && !item.range.is_empty())
			.map(|(index, item)| (index, item.after))
	}

	/// 書式が同じ部分を、測った幅と共に返す。タブは1つずつ分け、行の中の位置で幅を決める。
	///
	/// `position` は、行の始まりから部分の始まりまでの幅。
	fn measured<M: Measure>(
		&self,
		measure: &CachedMeasure<M>,
		span: usize,
		part: Range<usize>,
		position: f32,
	) -> Vec<(Range<usize>, f32)> {
		let style = self.style(span);
		let mut parts = Vec::new();
		let mut start = part.start;
		let mut position = position;

		for text in self.text[part].split_inclusive('\t') {
			let words = text.strip_suffix('\t').unwrap_or(text);
			let end = start + words.len();

			if !words.is_empty() {
				let width = measure.width(style, words);

				parts.push((start..end, width));
				position += width;
			}

			if words.len() < text.len() {
				let tabs = &self.paragraph.tabs;
				let first = tabs.style.as_ref().unwrap_or(self.style(0));
				let space = measure.width(first, " ") - first.letter_spacing;
				let next = tabs.size.end(position, space, first.letter_spacing);

				parts.push((end..end + 1, next - position));
				position = next;
			}

			start += text.len();
		}

		parts
	}

	/// 行の中の範囲を、書式と向きが同じまとまりにして測る。横の位置はまだ決めない。
	///
	/// `line_end` は行の終わりと、その後で消した空白の終わり。手前の空白は、段落の向きで並べる。
	/// `position` は、行の始まりから範囲の始まりまでの幅。
	fn runs<M: Measure>(
		&self,
		measure: &CachedMeasure<M>,
		range: Range<usize>,
		(line_end, skipped): (usize, usize),
		mut position: f32,
	) -> Vec<Run> {
		let edge = |span: usize, at: usize, level: u8, (index, width): (usize, f32)| Run {
			span,
			range: at..at,
			x: 0.0,
			width,
			gap: 0.0,
			level,
			replacement: None,
			edge: Some(index),
		};
		let visible_end = range.start + self.text[range.start..line_end].trim_end().len();
		let mut runs = Vec::new();

		for (span, part) in self.pieces(range) {
			let parts = match &self.directions {
				Some(directions) => directions.split(part.clone(), visible_end),
				None => vec![(part.clone(), 0)],
			};
			let level_of = |piece: Option<&(Range<usize>, u8)>| piece.map_or(0, |piece| piece.1);
			let (first, last) = (level_of(parts.first()), level_of(parts.last()));

			for opening in self.openings(part.start) {
				position += opening.1;
				runs.push(edge(span, part.start, first, opening));
			}

			for (part, level) in parts {
				for (range, width) in self.measured(measure, span, part, position) {
					position += width;
					runs.push(Run {
						span,
						range,
						x: 0.0,
						width,
						gap: 0.0,
						level,
						replacement: None,
						edge: None,
					});
				}
			}

			let skipped = match part.end == line_end {
				true => skipped,
				false => part.end,
			};

			for closing in self.closings(part.end, skipped) {
				position += closing.1;
				runs.push(edge(span, part.end, last, closing));
			}
		}

		runs
	}

	/// 位置を含むスパンを返す。末尾の位置には最後のスパンを使う。
	fn span_at(&self, offset: usize) -> usize {
		let found = self.spans.iter().position(|span| offset < span.end);

		found.unwrap_or(self.spans.len().saturating_sub(1))
	}

	/// 範囲の幅を、書式ごとに測って足す。`position` は、行の始まりから範囲の始まりまでの幅。
	pub fn width<M: Measure>(
		&self,
		measure: &CachedMeasure<M>,
		range: Range<usize>,
		position: f32,
	) -> f32 {
		self.pieces(range).fold(0.0, |width, (span, part)| {
			let before: f32 = self.openings(part.start).map(|(_, width)| width).sum();
			let after: f32 = (self.closings(part.end, part.end))
				.map(|(_, width)| width)
				.sum();
			let parts = self.measured(measure, span, part, position + width + before);

			width + before + after + parts.iter().map(|(_, width)| width).sum::<f32>()
		})
	}
}

/// 段落を行に分けて配置する。必ず1行以上を返す。
pub(super) fn break_lines<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	max_width: Option<f32>,
) -> Vec<Line> {
	let limit = max_width.filter(|_| source.paragraph.wrap);
	let ranges = split(source, measure, limit);
	let mut lines = Vec::with_capacity(ranges.len());
	let mut top = 0.0;

	for full_range in ranges {
		let line = place_line(source, measure, full_range, top);

		top += line.height;
		lines.push(line);
	}

	let clamp = (source.paragraph.max_lines).map(|lines| lines.max(1) as usize);

	if let Some(count) = clamp
		&& lines.len() > count
	{
		lines.truncate(count);

		if source.paragraph.ellipsis
			&& let Some(line) = lines.last_mut()
		{
			let width = max_width.unwrap_or(f32::INFINITY);

			truncate(source, measure, line, width, true);
		}
	} else if let Some(max_width) = max_width
		&& source.paragraph.ellipsis
		&& !source.paragraph.wrap
	{
		for line in &mut lines {
			truncate(source, measure, line, max_width, false);
		}
	}

	align(source, measure, &mut lines, max_width);
	lines
}

/// 各行の範囲を決める。範囲には行末の空白と改行文字を含む。
fn split<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	limit: Option<f32>,
) -> Vec<Range<usize>> {
	let text = &source.text;
	let mut lines = Vec::new();
	let mut line_start = 0;
	let mut segment_start = 0;
	let mut width = 0.0;

	for (end, opportunity) in linebreaks(text) {
		let segment = &text[segment_start..end];
		let visible_end = segment_start + segment.trim_end().len();

		if let Some(limit) = limit {
			let mut visible = source.width(measure, segment_start..visible_end, width);

			if segment_start > line_start && width + visible > limit + TOLERANCE {
				lines.push(line_start..segment_start);
				line_start = segment_start;
				width = 0.0;
				// タブの幅は、行の中の位置で変わる。
				visible = source.width(measure, segment_start..visible_end, width);
			}

			width += visible;
			width += source.width(
				measure,
				visible_end..trim_newline(text, visible_end..end),
				width,
			);
		}

		segment_start = end;

		// 文字列の末尾も Mandatory になるが、改行文字で終わるときだけ次の行がある。
		if opportunity == BreakOpportunity::Mandatory && ends_with_newline(&text[..end]) {
			lines.push(line_start..end);
			line_start = end;
			width = 0.0;
		}
	}

	lines.push(line_start..text.len());
	lines
}

/// 改行文字で終わるかを返す。
pub(super) fn ends_with_newline(text: &str) -> bool {
	text.ends_with(is_newline)
}

/// 改行を強制する文字かを返す。
fn is_newline(character: char) -> bool {
	matches!(
		character,
		'\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
	)
}

/// 範囲の終わりを、改行文字の手前にする。
pub(super) fn trim_newline(text: &str, range: Range<usize>) -> usize {
	range.start + text[range].trim_end_matches(is_newline).len()
}

/// 1行分の文字と高さを決める。揃えはまだ行わない。
pub(super) fn place_line<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	full_range: Range<usize>,
	top: f32,
) -> Line {
	let has_newline = ends_with_newline(&source.text[full_range.clone()]);
	let end = trim_newline(&source.text, full_range.clone());
	// 折り返した行だけ行末の空白を消す。利用者が打った末尾の空白は残す。
	let wrapped = !has_newline && full_range.end < source.text.len();
	let end = if wrapped {
		full_range.start + source.text[full_range.start..end].trim_end().len()
	} else {
		end
	};
	let range = full_range.start..end;
	let mut runs = source.runs(measure, range.clone(), (range.end, full_range.end), 0.0);
	let width = arrange(&mut runs, |_| 0.0);
	let (Extent { above, below }, raises) = line_extent(source, measure, &runs, range.start);

	Line {
		level: source.level(range.start),
		range,
		full_range,
		runs,
		x: 0.0,
		width,
		top,
		height: above + below,
		baseline: top + above,
		raises,
	}
}

/// まとまりを見た目の順に左から置き、全体の幅を返す。`gap` は、まとまりの後に空ける幅。
fn arrange(runs: &mut [Run], gap: impl Fn(usize) -> f32) -> f32 {
	let levels: Vec<u8> = runs.iter().map(|run| run.level).collect();
	let mut x = 0.0;

	for index in visual_order(&levels) {
		let run = &mut runs[index];
		let gap = gap(index);

		// 右から左へ書くまとまりの後は、見た目では左にある。
		run.x = if run.is_rtl() { x + gap } else { x };
		run.gap = gap;
		x += run.width + gap;
	}

	x
}

/// 行の基線より上と下の長さと、文中の要素ごとの持ち上げる長さを求める。文字のない行でも、その
/// 位置の書式の高さを持つ。
fn line_extent<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	runs: &[Run],
	offset: usize,
) -> (Extent, Vec<f32>) {
	let empty = [source.span_at(offset)];
	let spans = runs.iter().map(|run| run.span);
	let spans = spans.chain(empty.into_iter().filter(|_| runs.is_empty()));

	if !source.paragraph.boxes.is_empty() {
		let owner = |span| source.spans.get(span);
		let owners =
			spans.map(|span| owner(span).and_then(|range| innermost(source.paragraph, range)));

		return place(measure, source.paragraph, owners);
	}

	let extent = spans.fold(Extent::default(), |mut extent, span| {
		extent.cover(line_box(measure, source.style(span)));
		extent
	});

	(extent, Vec::new())
}

/// 幅に収まらない行の末尾を省略記号に置き換える。`force` は、収まる行にも省略記号を付ける。
pub(super) fn truncate<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	line: &mut Line,
	max_width: f32,
	force: bool,
) {
	if !force && line.width <= max_width + TOLERANCE {
		return;
	}

	let mut used: f32 = line.runs.iter().map(|run| run.width).sum();

	while let Some(run) = line.runs.pop() {
		used -= run.width;

		let style = source.style(run.span);
		let mark = measure.width(style, ELLIPSIS);
		let room = max_width - used - mark;
		let text = &source.text[run.range.clone()];
		// タブだけのまとまりの幅は、文字からは測れない。
		let width_of = |part: &str| match part.len() == text.len() {
			true => run.width,
			false => measure.width_once(style, part),
		};
		let kept = fitting_prefix(text, room, width_of);

		if kept == 0 && !line.runs.is_empty() {
			continue;
		}

		let end = run.range.start + kept;
		let width = width_of(&text[..kept]);

		if kept > 0 {
			line.runs.push(Run {
				range: run.range.start..end,
				width,
				..run.clone()
			});
		}

		line.runs.push(Run {
			range: end..end,
			width: mark,
			level: line.level,
			replacement: Some(ELLIPSIS),
			edge: None,
			..run.clone()
		});
		line.width = arrange(&mut line.runs, |_| 0.0);
		line.range.end = end;
		return;
	}
}

/// `room` に収まる先頭部分の長さを、文字の途中で切らないように返す。
fn fitting_prefix(text: &str, room: f32, width: impl Fn(&str) -> f32) -> usize {
	let mut ends: Vec<usize> = text
		.grapheme_indices(true)
		.map(|(start, _)| start)
		.collect();

	ends.push(text.len());
	let count = ends.partition_point(|&end| width(&text[..end]) <= room + TOLERANCE);

	ends[count.saturating_sub(1)]
}

/// 行を左右に動かして揃える。幅の指定がなければ、最も長い行を基準にする。
pub(super) fn align<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	lines: &mut [Line],
	max_width: Option<f32>,
) {
	let widest = lines.iter().map(|line| line.width).fold(0.0, f32::max);
	let container = max_width.unwrap_or(widest).max(widest);
	let text_len = source.text.len();

	for line in lines {
		let free = container - line.width;
		// 読み始める側は、段落の向きで変わる。
		let (start, end) = if line.is_rtl() {
			(free, 0.0)
		} else {
			(0.0, free)
		};
		let offset = match source.paragraph.align {
			TextAlign::Start => start,
			TextAlign::Center => free / 2.0,
			TextAlign::End => end,
			TextAlign::Justify => {
				let wrapped =
					line.range.end < line.full_range.end || line.full_range.end < text_len;
				let ends_paragraph =
					ends_with_newline(&source.text[line.full_range.clone()]) || !wrapped;

				// 省略記号のある行は、配り直すと記号が消える。
				let cut = line.runs.iter().any(|run| run.replacement.is_some());

				if !ends_paragraph && !cut && max_width.is_some() {
					justify(source, measure, line, free);
				}

				// 空きを配った行は、幅いっぱいに広がっている。
				if line.is_rtl() {
					container - line.width
				} else {
					0.0
				}
			}
		};

		line.x = offset;

		for run in &mut line.runs {
			run.x += offset;
		}
	}
}

/// 行を区切れる位置に空きを均等に配る。
fn justify<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	line: &mut Line,
	free: f32,
) {
	let text = &source.text[line.range.clone()];
	let mut starts: Vec<usize> = linebreaks(text)
		.map(|(end, _)| line.range.start + end)
		.collect();

	starts.pop();

	if starts.is_empty() || free <= 0.0 {
		return;
	}

	let gap = free / starts.len() as f32;
	let mut runs = Vec::new();
	let mut last_runs = Vec::new();
	let mut start = line.range.start;
	let mut position = 0.0;

	starts.push(line.range.end);

	for end in starts {
		let part = source.runs(
			measure,
			start..end,
			(line.range.end, line.full_range.end),
			position,
		);

		position += part.iter().map(|run| run.width).sum::<f32>();
		runs.extend(part);
		last_runs.push(runs.len() - 1);
		start = end;
	}

	// 行の終わりには空きを置かない。
	last_runs.pop();
	arrange(&mut runs, |index| {
		if last_runs.binary_search(&index).is_ok() {
			gap
		} else {
			0.0
		}
	});

	line.runs = runs;
	line.width += free;
}
