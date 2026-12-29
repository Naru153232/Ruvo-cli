//! 文中の要素の余白を、字形の間に空ける幅として段落に挟む。
//!
//! Parley は、文字列の中の U+FFFC の所にだけ幅を空けられる。元の文字列にない文字が増えるので、
//! 位置を直すための表を持つ。

use std::ops::Range;

use parley::{InlineBox, VerticalAlign};
use ruvo_platform::{InlineAlign, Paragraph};
use unicode_linebreak::linebreaks;

/// 幅を空ける所に置く文字。
pub const SPACER: char = '\u{fffc}';
/// 前後で改行させない、幅のない文字。
pub const JOINER: char = '\u{2060}';

/// 挟んだ文字の並び。
struct Inserted {
	/// 元の文字列での位置。
	at: usize,
	/// 挟んだ文字のバイト数。
	len: usize,
}

/// 挟む文字の1つ。
pub enum Mark {
	/// 改行させない文字。
	Joiner,
	/// 文中の要素の端。
	Spacer { index: usize, width: f32 },
}

/// 元の文字列の位置と、挟んだ後の文字列の位置の対応。
#[derive(Default)]
pub struct Inserts(Vec<Inserted>);

impl Inserts {
	/// 挟んだ所を記録する。前から順に呼ぶ。
	fn push(&mut self, at: usize, len: usize) {
		self.0.push(Inserted { at, len });
	}

	/// 元の位置を、挟んだ文字の前の位置に直す。
	pub fn before(&self, offset: usize) -> usize {
		let earlier = self.0.iter().filter(|part| part.at < offset);

		offset + earlier.map(|part| part.len).sum::<usize>()
	}

	/// 元の位置を、挟んだ文字の後の位置に直す。
	pub fn after(&self, offset: usize) -> usize {
		let earlier = self.0.iter().filter(|part| part.at <= offset);

		offset + earlier.map(|part| part.len).sum::<usize>()
	}

	/// 挟んだ後の位置を、元の位置に直す。
	pub fn original(&self, shown: usize) -> usize {
		let mut extra = 0;

		for part in &self.0 {
			let start = part.at + extra;

			if shown <= start {
				break;
			}

			if shown < start + part.len {
				return part.at;
			}

			extra += part.len;
		}

		shown - extra
	}
}

/// 段落に挟む文字を、位置の順に返す。
pub fn marks(paragraph: &Paragraph, text: &str) -> Vec<(usize, Vec<Mark>)> {
	let boxes = || paragraph.boxes.iter().enumerate();
	let used = |range: &Range<usize>| !range.is_empty();
	let mut places: Vec<usize> = boxes()
		.filter(|(_, item)| used(&item.range))
		.flat_map(|(_, item)| {
			let start = (item.before != 0.0).then_some(item.range.start);
			let end = (item.after != 0.0).then_some(item.range.end);

			start.into_iter().chain(end)
		})
		.collect();

	places.sort_unstable();
	places.dedup();

	if places.is_empty() {
		return Vec::new();
	}

	let breaks: Vec<usize> = linebreaks(text).map(|(at, _)| at).collect();

	places
		.into_iter()
		.map(|at| {
			let can_break = at == 0 || breaks.binary_search(&at).is_ok();
			let mut marks = Vec::new();

			// 内側から閉じる。閉じる側の余白は、前の文字から離れない。
			for (index, item) in boxes().rev() {
				if used(&item.range) && item.range.end == at && item.after != 0.0 {
					marks.push(Mark::Joiner);
					marks.push(Mark::Spacer {
						index,
						width: item.after,
					});
				}
			}

			if !can_break {
				marks.push(Mark::Joiner);
			}

			// 開く側の余白は、次の文字から離れない。
			for (index, item) in boxes() {
				if used(&item.range) && item.range.start == at && item.before != 0.0 {
					marks.push(Mark::Spacer {
						index,
						width: item.before,
					});
					marks.push(Mark::Joiner);
				}
			}

			(at, marks)
		})
		.collect()
}

/// 挟む文字を文字列に足し、挟んだ所と、空ける幅を記録する。
pub fn insert(
	text: &mut String,
	at: usize,
	marks: &[Mark],
	inserts: &mut Inserts,
	spacers: &mut Vec<InlineBox>,
) {
	let start = text.len();

	for mark in marks {
		match mark {
			Mark::Joiner => text.push(JOINER),
			Mark::Spacer { index, width } => {
				spacers.push(InlineBox {
					id: *index as u64,
					index: text.len(),
					width: *width,
					height: 0.0,
					// 上端を、要素の基線に重ねる。
					baseline: Some(0.0),
					vertical_align: VerticalAlign::BASELINE,
				});
				text.push(SPACER);
			}
		}
	}

	inserts.push(at, text.len() - start);
}

/// 上下の揃え方を、Parley の値にする。
pub fn vertical_align(align: InlineAlign) -> VerticalAlign {
	match align {
		InlineAlign::Baseline => VerticalAlign::BASELINE,
		InlineAlign::Raise(length) => VerticalAlign::length(length),
		InlineAlign::Sub => VerticalAlign::SUB,
		InlineAlign::Super => VerticalAlign::SUPER,
		InlineAlign::Middle => VerticalAlign::MIDDLE,
		InlineAlign::TextTop => VerticalAlign::TEXT_TOP,
		InlineAlign::TextBottom => VerticalAlign::TEXT_BOTTOM,
		InlineAlign::Top => VerticalAlign::TOP,
		InlineAlign::Bottom => VerticalAlign::BOTTOM,
	}
}
