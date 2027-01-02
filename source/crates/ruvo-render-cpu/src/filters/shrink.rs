//! 大きなぼかしを、縮めた面でかけるための縮小と拡大。
//!
//! ガウスぼかしの重みは標準偏差に比例して増える。面を 1/n に縮めると画素数も重みも減る。
//! 縮小は n 画素の平均、拡大は直線の補間にし、それで増える広がりはぼかしから差し引く。

use super::PIXEL;

/// 縮めた面にも残す標準偏差の目安。これより小さくすると、ます目の形が見えやすい。
const KEEP: f64 = 4.0;

/// 縮める倍率の上限。
const MOST: usize = 16;

/// 標準偏差に合う、縮める倍率を返す。小さなぼかしは 1 で、縮めない。
pub(super) fn factor(sigma: f64) -> usize {
	if !sigma.is_finite() {
		return 1;
	}

	((sigma / KEEP) as usize).clamp(1, MOST)
}

/// 縮小と拡大で広がる分を除いた、縮めた面の画素で表す標準偏差を返す。
pub(super) fn remaining(sigma: f64, factor: usize) -> f32 {
	if factor == 1 {
		return sigma as f32;
	}

	let length = factor as f64;
	// n 画素の平均の分散と、直線の補間の分散を足したもの。
	let added = (length * length - 1.0) / 12.0 + length * length / 6.0;

	((sigma * sigma - added).max(0.0).sqrt() / length) as f32
}

/// 横 `across`、縦 `down` 画素ごとに平均して縮める。範囲の外は端の画素を数える。
pub(super) fn reduce(
	pixels: &[u8],
	(width, height): (usize, usize),
	(across, down): (usize, usize),
) -> (Vec<f32>, (usize, usize)) {
	let size = (width.div_ceil(across), height.div_ceil(down));
	let mut output = Vec::with_capacity(size.0 * size.1 * PIXEL);
	let share = 1.0 / (across * down) as f32;

	for y in 0..size.1 {
		for x in 0..size.0 {
			let mut sum = [0u32; PIXEL];

			for row in y * down..(y + 1) * down {
				let row = row.min(height - 1) * width;

				for column in x * across..(x + 1) * across {
					let at = (row + column.min(width - 1)) * PIXEL;

					for channel in 0..PIXEL {
						sum[channel] += u32::from(pixels[at + channel]);
					}
				}
			}

			output.extend(sum.map(|value| value as f32 * share));
		}
	}

	(output, size)
}

/// 元の画素の中心が、縮めた面のどの2画素の間にあるかと、後ろの画素の重みを返す。
fn between(length: usize, small: usize, factor: usize) -> Vec<(usize, usize, f32)> {
	(0..length)
		.map(|at| {
			let place = ((at as f32 + 0.5) / factor as f32 - 0.5).max(0.0);
			let first = (place as usize).min(small - 1);
			let next = (first + 1).min(small - 1);

			(first, next, place - first as f32)
		})
		.collect()
}

/// 縮めた面を、直線の補間で元の大きさに戻して書き込む。
pub(super) fn enlarge(
	small: &[f32],
	(small_width, small_height): (usize, usize),
	pixels: &mut [u8],
	(width, height): (usize, usize),
	(across, down): (usize, usize),
) {
	let columns = between(width, small_width, across);
	let rows = between(height, small_height, down);
	let lines = pixels.chunks_exact_mut(width * PIXEL);

	for (line, &(top, bottom, lower)) in lines.zip(&rows) {
		let (top, bottom) = (top * small_width, bottom * small_width);

		for (pixel, &(left, right, after)) in
			line.as_chunks_mut::<PIXEL>().0.iter_mut().zip(&columns)
		{
			for (channel, value) in pixel.iter_mut().enumerate() {
				let read = |at: usize| small[at * PIXEL + channel];
				let upper = read(top + left) + (read(top + right) - read(top + left)) * after;
				let under =
					read(bottom + left) + (read(bottom + right) - read(bottom + left)) * after;

				*value = (upper + (under - upper) * lower).round().clamp(0.0, 255.0) as u8;
			}
		}
	}
}
