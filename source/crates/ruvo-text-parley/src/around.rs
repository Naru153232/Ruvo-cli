//! 行ごとに、避ける範囲の横へ文字を並べる。

use parley::{Layout, YieldData};
use ruvo_platform::{Color, Exclusion, LineBand, next_opening};

/// 幅の計算の誤差で、収まるはずの行が折り返すのを防ぐ。
const TOLERANCE: f32 = 0.01;

/// 段落を、`exclusions` を避けながら行に分ける。揃え方は先に決めておく。
pub fn break_lines(layout: &mut Layout<Color>, width: f32, exclusions: &[Exclusion]) {
	let mut breaker = layout.break_lines();

	breaker
		.state_mut()
		.set_layout_max_advance(width + TOLERANCE);

	loop {
		let mut top = breaker.state().line_y() as f32;
		// これまでに試した行の高さ。高い行ほど、多くの範囲に触れる。
		let mut height = 0.0;

		loop {
			let band = LineBand::new(exclusions, width, top, height);
			let state = breaker.state_mut();

			state.set_line_x(band.start);
			state.set_line_y(top.into());
			state.set_line_max_advance(band.width() + TOLERANCE);

			let line = match breaker.break_next() {
				Some(YieldData::LineBreak(line)) => line,
				// 文字のほかで止まる指定はしていない。
				Some(_) => continue,
				None => {
					breaker.finish();
					return;
				}
			};
			let advance = line.metrics.advance - line.metrics.hanging_advance;

			if band.is_limited(width)
				&& !band.fits(advance)
				&& let Some(next) = next_opening(exclusions, top)
			{
				breaker.revert();
				top = next;
				height = 0.0;
				continue;
			}

			let tall = line.metrics.line_height;

			if LineBand::new(exclusions, width, top, tall).is_narrower(band) {
				breaker.revert();
				height = tall;
				continue;
			}

			break;
		}
	}
}
