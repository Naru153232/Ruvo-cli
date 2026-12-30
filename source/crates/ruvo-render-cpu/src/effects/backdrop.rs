//! 背景を読むときに、先に計算したぼかしや射影を再計算しないための記録。

use ruvo_platform::{Color, Command, Filter};
use vello_cpu::kurbo::Affine;

use super::Layer;
use crate::workspace::{MAX_REACH, crop};
use crate::{Area, CpuRenderer, filters};

/// 今の面の描画状態。半透明のまとまりを閉じる前に背景を読む場合だけ、命令と計算結果を残す。
pub(super) struct Background<'a> {
	base: Affine,
	limit: Area,
	color: Color,
	depth: usize,
	steps: Option<Vec<(&'a Command, Option<Layer>)>>,
}

/// vello_cpu は半透明のまとまりを閉じないと画素を読み出せない。
fn needs_copy(commands: &[Command]) -> bool {
	let mut depth = 0_usize;

	for command in commands {
		match command {
			Command::PushOpacity(_) => depth += 1,
			Command::PopOpacity => depth = depth.saturating_sub(1),
			Command::Backdrop { .. } if depth > 0 => return true,
			_ => {}
		}
	}

	false
}

impl<'a> Background<'a> {
	/// 元の面を読み出せるときは、別の記録を作らない。
	pub(super) fn new(commands: &[Command], base: Affine, limit: Area, color: Color) -> Self {
		Self {
			base,
			limit,
			color,
			depth: 0,
			steps: needs_copy(commands).then(Vec::new),
		}
	}

	/// 効果のある命令は画素を共有する。入れ子の命令をもう一度たどる必要はない。
	pub(super) fn remember(&mut self, command: &'a Command, layer: Option<Layer>) {
		let Some(steps) = &mut self.steps else {
			return;
		};

		match command {
			Command::PushOpacity(_) => self.depth += 1,
			Command::PopOpacity => self.depth = self.depth.saturating_sub(1),
			_ => {}
		}

		steps.push((command, layer));
	}

	/// 元の面では半透明のまとまりを開いたまま、読み取り用の面だけを閉じて画素にする。
	fn read(&self, renderer: &mut CpuRenderer, region: Area) -> Vec<u8> {
		let Some(steps) = self.steps.as_ref().filter(|_| self.depth > 0) else {
			return renderer.read_region(region, self.color);
		};
		let size = (renderer.context.width(), renderer.context.height());

		renderer.offscreen(size, region, self.color, |copy| {
			let mut transforms = vec![self.base];

			copy.context.set_transform(self.base);

			for (command, layer) in steps {
				copy.draw_step(command, layer.as_ref(), &mut transforms);
			}

			for _ in 0..self.depth {
				copy.context.pop_layer();
			}
		})
	}
}

impl CpuRenderer {
	/// 効果1つにつき、その形と周囲の画素だけを1回読む。画面外の形は読み出さない。
	pub(super) fn backdrop(
		&mut self,
		behind: &Background<'_>,
		shown: Area,
		filters: &[Filter],
		transform: Affine,
	) -> Option<Layer> {
		if shown.is_empty() || filters.is_empty() {
			return None;
		}

		let reach = filters::reach(filters, transform).min(MAX_REACH) as u16;
		let region = shown.widen(reach).intersect(&behind.limit);

		#[cfg(test)]
		self.backdrops.push(region);

		let mut pixels = behind.read(self, region);

		for filter in filters {
			filters::apply(
				&mut pixels,
				region.width(),
				region.height(),
				filter,
				transform,
			);
		}

		Some(Layer::new(shown, crop(pixels, region, shown)))
	}
}
