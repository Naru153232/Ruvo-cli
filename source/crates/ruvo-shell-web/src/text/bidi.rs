//! 右から左へ書く文字と、左から右へ書く文字が混ざる行の並びを求める。
//!
//! 主な機能
//! - 段落ごとの書く向きと、文字ごとの向きの判定
//! - 同じ向きの文字のまとまりへの分割
//! - まとまりを見た目の順に並べる計算
//!
//! 向きは Unicode の双方向アルゴリズム（UAX #9）で決まる。段落の向きは、右から左への指定が
//! なければ、ほかの OS と同じく最初に現れる向きの決まった文字に合わせる。

use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};

/// 段落全体の文字の向き。左から右へ書くだけの段落では作らない。
pub(super) struct Directions {
	/// バイトごとの向きの深さ。奇数なら右から左へ書く。
	levels: Vec<u8>,
	/// 改行で区切った範囲と、その向きの深さ。
	paragraphs: Vec<(Range<usize>, u8)>,
	/// 文字のない段落の向きの深さ。
	empty: u8,
}

impl Directions {
	/// 向きを調べる。`rtl` は、段落を右から左へ書く指定。指定も、その向きの文字もなければ `None`。
	pub fn new(text: &str, rtl: bool) -> Option<Self> {
		if !rtl && !text.chars().any(may_be_right_to_left) {
			return None;
		}

		let info = BidiInfo::new(text, rtl.then(Level::rtl));
		let paragraphs = (info.paragraphs.iter())
			.map(|paragraph| (paragraph.range.clone(), paragraph.level.number()))
			.collect();

		Some(Self {
			levels: info.levels.iter().map(|level| level.number()).collect(),
			paragraphs,
			empty: u8::from(rtl),
		})
	}

	/// 位置を含む段落の向きの深さを返す。末尾の改行の後は、前の段落と同じにする。
	pub fn base(&self, offset: usize) -> u8 {
		let index = (self.paragraphs).partition_point(|(range, _)| range.end <= offset);
		let last = self.paragraphs.len().saturating_sub(1);

		self.paragraphs
			.get(index.min(last))
			.map_or(self.empty, |(_, level)| *level)
	}

	/// 行の中の範囲を、同じ深さの部分に分ける。
	///
	/// `visible_end` は、行末の空白を除いた終わり。行末の空白は段落の向きで並べる。
	pub fn split(&self, range: Range<usize>, visible_end: usize) -> Vec<(Range<usize>, u8)> {
		let base = self.base(range.start);
		let mut parts: Vec<(Range<usize>, u8)> = Vec::new();

		for offset in range {
			let level = if offset < visible_end {
				self.levels[offset]
			} else {
				base
			};

			match parts.last_mut() {
				Some((part, last)) if *last == level => part.end = offset + 1,
				_ => parts.push((offset..offset + 1, level)),
			}
		}

		parts
	}
}

/// 右から左へ書く文字か、向きを変える制御文字の可能性があるかを返す。
fn may_be_right_to_left(character: char) -> bool {
	matches!(
		u32::from(character),
		0x0590..=0x08FF
			| 0x200F
			| 0x202B
			| 0x202E
			| 0x2067
			| 0xFB1D..=0xFDFF
			| 0xFE70..=0xFEFF
			| 0x10800..=0x10FFF
			| 0x1E800..=0x1EFFF
	)
}

/// 深さから、右から左へ書くかを返す。
pub(super) fn is_right_to_left(level: u8) -> bool {
	level % 2 == 1
}

/// 文字の順に並んだまとまりを、見た目の左からの順に直す。元の番号の並びを返す。
pub(super) fn visual_order(levels: &[u8]) -> Vec<usize> {
	let mut order: Vec<usize> = (0..levels.len()).collect();
	let highest = levels.iter().copied().max().unwrap_or(0);

	// 深いものから順に、続いている部分を裏返す。
	for level in (1..=highest).rev() {
		let mut start = 0;

		while start < order.len() {
			let is_deep = |&&index: &&usize| levels[index] >= level;
			let length = order[start..].iter().take_while(is_deep).count();

			order[start..start + length].reverse();
			start += length.max(1);
		}
	}

	order
}
