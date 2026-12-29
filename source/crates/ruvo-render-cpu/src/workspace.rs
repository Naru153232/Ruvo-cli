//! 効果をかける中身を描く、別の作業領域の位置と大きさ。
//!
//! 影やぼかしは、画面の外や切り抜いた部分の中身からも届く。見える範囲より広く描いてから効果を
//! かけ、見える部分だけを切り出す。

use ruvo_platform::{Command, Filter};
use vello_cpu::kurbo::Affine;

use crate::bounds::{Area, Fonts};
use crate::{PIXEL, damage, filters};

/// 見える範囲から四方へ広げる画素の数の上限。大きなぼかしで、作業領域が増えすぎないようにする。
const MAX_REACH: f64 = 1024.0;

/// 作業領域。座標は、見える範囲の左上から `margin` だけ外側を原点とする。
pub struct Workspace {
	/// 作業領域の座標での、中身の変形。
	pub transform: Affine,
	/// 描ける範囲の全体。
	pub size: (u16, u16),
	/// 中身と、効果の届く部分。
	pub source: Area,
	/// `source` のうち、見える部分。描画面の座標で表す。
	pub shown: Area,
	/// 描画面の座標に直すために足す値。
	offset: (i32, i32),
}

impl Workspace {
	/// `limit` の中に見えるものがあれば、作業領域を決める。
	pub fn new(
		commands: &[Command],
		filters: &[Filter],
		transform: Affine,
		limit: Area,
		fonts: &mut Fonts,
	) -> Option<Self> {
		if limit.is_empty() {
			return None;
		}

		let margin = filters::reach(filters, transform).min(MAX_REACH) as u16;
		let around = |length: u16| length.saturating_add(margin.saturating_mul(2));
		let size = (around(limit.width()), around(limit.height()));
		let offset = (
			i32::from(limit.left) - i32::from(margin),
			i32::from(limit.top) - i32::from(margin),
		);
		// 画素の単位でずらすので、縁の混ざり方は変わらない。
		let transform = Affine::translate((-f64::from(offset.0), -f64::from(offset.1))) * transform;
		let whole = Area::whole(size);
		let content = damage::extent(commands, transform, whole, fonts);

		if content.is_empty() {
			return None;
		}

		let source = content.widen(margin).intersect(&whole);
		let shown = source.shifted(offset.0, offset.1).intersect(&limit);

		(!shown.is_empty()).then_some(Self {
			transform,
			size,
			source,
			shown,
			offset,
		})
	}

	/// `source` の画素から、見える部分だけを切り出す。
	pub fn cut(&self, pixels: &[u8]) -> Vec<u8> {
		let part = self.shown.shifted(-self.offset.0, -self.offset.1);
		let row = usize::from(self.source.width()) * PIXEL;
		let left = usize::from(part.left - self.source.left) * PIXEL;
		let width = usize::from(part.width()) * PIXEL;

		pixels
			.chunks_exact(row)
			.skip(usize::from(part.top - self.source.top))
			.take(usize::from(part.height()))
			.flat_map(|line| &line[left..left + width])
			.copied()
			.collect()
	}
}

/// `start` の `PushFilter` か `PushProjection` を閉じる命令の位置を返す。なければ末尾。
pub fn closing(commands: &[Command], start: usize) -> usize {
	let mut depth = 0usize;

	for (index, command) in commands.iter().enumerate().skip(start) {
		match command {
			Command::PushFilter(_) | Command::PushProjection { .. } => depth += 1,
			Command::PopFilter | Command::PopProjection => {
				depth -= 1;

				if depth == 0 {
					return index;
				}
			}
			_ => {}
		}
	}

	commands.len()
}
