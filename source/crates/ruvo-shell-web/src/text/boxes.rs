//! 文字を囲む文中の要素の、余白と上下の位置を求める。

use std::ops::Range;

use ruvo_platform::{BoxPart, InlineAlign, Paragraph, Rect, TextStyle};

use super::lines::{Line, Run};
use super::measure::{CachedMeasure, Measure};

/// 小文字の高さの、文字の大きさに対する割合。ブラウザの計測では求められないので、決めておく。
const X_HEIGHT: f32 = 0.5;

/// 基線から上と下の長さ。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Extent {
	pub above: f32,
	pub below: f32,
}

impl Extent {
	/// 両方を含む長さにする。
	pub fn cover(&mut self, other: Self) {
		self.above = self.above.max(other.above);
		self.below = self.below.max(other.below);
	}

	/// 全体を `raise` だけ持ち上げる。
	fn raised(self, raise: f32) -> Self {
		Self {
			above: self.above + raise,
			below: self.below - raise,
		}
	}
}

/// 書式の行の高さを返す。
pub(super) fn line_box<M: Measure>(measure: &CachedMeasure<M>, style: &TextStyle) -> Extent {
	let metrics = measure.metrics(style);
	let content = metrics.ascent + metrics.descent;
	// CSS と同じく、行の高さとの差を上下に半分ずつ分ける。
	let leading = style.line_height.map_or(0.0, |height| height - content) / 2.0;

	Extent {
		above: metrics.ascent + leading,
		below: metrics.descent + leading,
	}
}

/// 要素の基線を、外側の要素の基線から持ち上げる長さを返す。行の端にそろえる要素は 0。
fn raise<M: Measure>(
	measure: &CachedMeasure<M>,
	align: InlineAlign,
	own: Extent,
	parent: &TextStyle,
) -> f32 {
	let outer = measure.metrics(parent);

	match align {
		InlineAlign::Baseline | InlineAlign::Top | InlineAlign::Bottom => 0.0,
		InlineAlign::Raise(length) => length,
		InlineAlign::Sub => -parent.size / 5.0,
		InlineAlign::Super => parent.size / 3.0,
		InlineAlign::Middle => (parent.size * X_HEIGHT - own.above + own.below) / 2.0,
		InlineAlign::TextTop => outer.ascent - own.above,
		InlineAlign::TextBottom => own.below - outer.descent,
	}
}

/// 文中の要素が入った行の高さと、要素ごとに持ち上げる長さを返す。
///
/// `top` と `bottom` の要素は、ほかの部分で行の高さが決まってから、中身ごと行の端に寄せる。
pub(super) fn place<M: Measure>(
	measure: &CachedMeasure<M>,
	paragraph: &Paragraph,
	owners: impl Iterator<Item = Option<usize>>,
) -> (Extent, Vec<f32>) {
	let boxes = &paragraph.boxes;
	let fallback = TextStyle::default();
	let base = (paragraph.tabs.style.as_ref())
		.or(paragraph.spans.first().map(|span| &span.style))
		.unwrap_or(&fallback);
	let mut used = vec![false; boxes.len()];
	let mut raises = vec![0.0; boxes.len()];
	// 行の端にそろえる要素のうち、最も内側で囲むもの。
	let mut anchors: Vec<Option<usize>> = vec![None; boxes.len()];
	let mut groups = vec![Extent::default(); boxes.len()];
	let mut line = line_box(measure, base);

	for mut owner in owners {
		while let Some(index) = owner.filter(|index| !used[*index]) {
			used[index] = true;
			owner = boxes[index].parent;
		}
	}

	for (index, item) in boxes.iter().enumerate() {
		let own = line_box(measure, &item.style);
		let is_edge = matches!(item.align, InlineAlign::Top | InlineAlign::Bottom);
		let (style, from, anchor) = match item.parent {
			Some(parent) => (&boxes[parent].style, raises[parent], anchors[parent]),
			None => (base, 0.0, None),
		};

		if is_edge {
			anchors[index] = Some(index);
		} else {
			anchors[index] = anchor;
			raises[index] = from + raise(measure, item.align, own, style);
		}

		if used[index] {
			match anchors[index] {
				Some(anchor) => groups[anchor].cover(own.raised(raises[index])),
				None => line.cover(own.raised(raises[index])),
			}
		}
	}

	let edges = || (0..boxes.len()).filter(|index| used[*index] && anchors[*index] == Some(*index));

	for index in edges() {
		let height = groups[index].above + groups[index].below;
		let missing = (height - line.above - line.below).max(0.0);

		match boxes[index].align {
			InlineAlign::Top => line.below += missing,
			_ => line.above += missing,
		}
	}

	for (index, anchor) in anchors.iter().enumerate() {
		if let Some(anchor) = *anchor {
			raises[index] += match boxes[anchor].align {
				InlineAlign::Top => line.above - groups[anchor].above,
				_ => groups[anchor].below - line.below,
			};
		}
	}

	(line, raises)
}

/// 範囲を囲む、最も内側の文中の要素を返す。
pub(super) fn innermost(paragraph: &Paragraph, range: &Range<usize>) -> Option<usize> {
	(paragraph.boxes.iter()).rposition(|item| {
		item.range.start <= range.start && range.end <= item.range.end && !item.range.is_empty()
	})
}

/// 1行の中で、文中の要素が占める範囲を返す。行に入っていなければ `None`。
fn part<M: Measure>(
	measure: &CachedMeasure<M>,
	paragraph: &Paragraph,
	line: &Line,
	index: usize,
) -> Option<Rect> {
	let item = &paragraph.boxes[index];
	let is_inside = |run: &&Run| match run.edge {
		// 同じ位置で隣り合う要素の余白は、範囲だけでは区別できない。
		Some(edge) => contains(paragraph, index, edge),
		None => {
			item.range.start <= run.range.start
				&& run.range.end <= item.range.end
				&& !item.range.is_empty()
		}
	};
	let runs = || line.runs.iter().filter(is_inside);
	let left = runs().map(|run| run.x).reduce(f32::min)?;
	let right = runs().map(|run| run.x + run.width).fold(left, f32::max);
	let metrics = measure.metrics(&item.style);

	Some(Rect::new(
		left,
		line.baseline - line.raises[index] - metrics.ascent,
		right - left,
		metrics.ascent + metrics.descent,
	))
}

/// 要素 `inner` が、`outer` 自身かその中にあるかを返す。
fn contains(paragraph: &Paragraph, outer: usize, inner: usize) -> bool {
	let mut next = Some(inner);

	while let Some(index) = next.filter(|index| *index > outer) {
		next = paragraph.boxes[index].parent;
	}

	next == Some(outer)
}

/// 文中の要素の位置を、行ごとに返す。
pub(super) fn parts<M: Measure>(
	measure: &CachedMeasure<M>,
	paragraph: &Paragraph,
	lines: &[Line],
) -> Vec<BoxPart> {
	let mut parts = Vec::new();

	for index in 0..paragraph.boxes.len() {
		let first = parts.len();

		parts.extend(lines.iter().filter_map(|line| {
			Some(BoxPart {
				index,
				rect: part(measure, paragraph, line, index)?,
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
