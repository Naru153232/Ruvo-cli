//! 行ごとに、避ける範囲の横へ文字を並べる。

use std::ops::Range;

use ruvo_platform::{Exclusion, LineBand, next_opening};
use unicode_linebreak::{BreakOpportunity, linebreaks};

use super::lines::{Line, Source, align, ends_with_newline, place_line, trim_newline, truncate};
use super::measure::{CachedMeasure, Measure};

/// 段落を行に分ける。最初の単語が収まらない行は、避ける範囲が終わる所まで下げる。
pub(super) fn break_lines_around<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	width: f32,
	exclusions: &[Exclusion],
) -> Vec<Line> {
	let breaks: Vec<_> = linebreaks(&source.text).collect();
	let most = (source.paragraph.max_lines).map_or(usize::MAX, |lines| lines.max(1) as usize);
	let mut lines: Vec<Line> = Vec::new();
	let mut start = Some(0);
	let mut top = 0.0;

	while let Some(at) = start.filter(|_| lines.len() < most) {
		let (mut line, band) = one_line(source, measure, (&breaks[..], at), width, exclusions, top);
		let is_last = line.full_range.end >= source.text.len()
			&& !ends_with_newline(&source.text[line.full_range.clone()]);
		let is_cut = source.paragraph.max_lines.is_some() && lines.len() + 1 == most && !is_last;

		if source.paragraph.ellipsis && (is_cut || !source.paragraph.wrap) {
			truncate(source, measure, &mut line, band.width(), is_cut);
		}

		start = (!is_last).then_some(line.full_range.end);
		top = line.top + line.height;
		// 揃える幅は、行ごとに違う。
		align(
			source,
			measure,
			std::slice::from_mut(&mut line),
			Some(band.width()),
		);
		line.x += band.start;

		for run in &mut line.runs {
			run.x += band.start;
		}

		lines.push(line);
	}

	lines
}

/// `start` から始まる1行を、範囲を避けて置く。使った横の範囲も返す。
fn one_line<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	(breaks, start): (&[(usize, BreakOpportunity)], usize),
	width: f32,
	exclusions: &[Exclusion],
	mut top: f32,
) -> (Line, LineBand) {
	// これまでに試した行の高さ。高い行ほど、多くの範囲に触れる。
	let mut height = 0.0;

	loop {
		let band = LineBand::new(exclusions, width, top, height);
		let limit = source.paragraph.wrap.then_some(band.width());
		let range = next_range(source, measure, breaks, start, limit);
		let line = place_line(source, measure, range, top);

		if band.is_limited(width)
			&& !band.fits(line.width)
			&& let Some(next) = next_opening(exclusions, top)
		{
			top = next;
			height = 0.0;
			continue;
		}

		if LineBand::new(exclusions, width, top, line.height).is_narrower(band) {
			height = line.height;
			continue;
		}

		return (line, band);
	}
}

/// `start` から始まり、幅 `limit` に収まる行の範囲を返す。少なくとも1つの単語を含む。
fn next_range<M: Measure>(
	source: &Source<'_>,
	measure: &CachedMeasure<M>,
	breaks: &[(usize, BreakOpportunity)],
	start: usize,
	limit: Option<f32>,
) -> Range<usize> {
	let text = &source.text;
	let first = breaks.partition_point(|(end, _)| *end <= start);
	let mut from = start;
	let mut width = 0.0;

	for (end, opportunity) in &breaks[first..] {
		if let Some(limit) = limit {
			let visible_end = from + text[from..*end].trim_end().len();

			width += source.width(measure, from..visible_end, width);

			if from > start && width > limit + super::lines::TOLERANCE {
				return start..from;
			}

			let spaces = visible_end..trim_newline(text, visible_end..*end);

			width += source.width(measure, spaces, width);
		}

		from = *end;

		if *opportunity == BreakOpportunity::Mandatory && ends_with_newline(&text[..*end]) {
			break;
		}
	}

	start..from
}
