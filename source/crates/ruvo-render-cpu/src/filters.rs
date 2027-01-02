//! `filter` と `backdrop-filter` の効果を、描いた画素にかける。
//!
//! 画素はアルファを乗算済みの RGBA8 で、行の間に隙間はない。
//! 範囲の外は、端の画素が続いているものとして扱う。

mod shrink;

use ruvo_platform::{Color, Filter};
use vello_cpu::kurbo::Affine;

use crate::workspace::MAX_REACH;

/// 1画素のバイト数。
const PIXEL: usize = 4;

/// 要素の座標で円いぼかしの、画素の座標での広がり。標準偏差1に対する分散と共分散で表す。
#[derive(Clone, Copy)]
struct Spread {
	across: f64,
	both: f64,
	down: f64,
}

impl Spread {
	/// 変形した後の広がりを返す。縦横で倍率が違えば、だ円になる。
	fn new(transform: Affine) -> Self {
		let [a, b, c, d, _, _] = transform.as_coeffs();

		Self {
			across: a * a + c * c,
			both: a * b + c * d,
			down: b * b + d * d,
		}
	}

	/// 横と縦のうち、広い方の標準偏差を返す。
	fn widest(&self) -> f64 {
		self.across.max(self.down).sqrt()
	}
}

/// 影をずらす長さを、要素の座標から画素の座標に直す。回転と反転も反映する。
fn shift(transform: Affine, x: f32, y: f32) -> (f64, f64) {
	let [a, b, c, d, _, _] = transform.as_coeffs();
	let (x, y) = (f64::from(x), f64::from(y));

	(a * x + c * y, b * x + d * y)
}

/// 効果によって、内容の外側へ広がる最大の画素数を返す。
pub fn reach(filters: &[Filter], transform: Affine) -> f64 {
	let scale = Spread::new(transform).widest();

	(filters.iter())
		.map(|filter| match *filter {
			Filter::DropShadow { x, y, blur, .. } => {
				let (across, down) = shift(transform, x, y);

				3.0 * f64::from(blur) * scale + across.abs().max(down.abs())
			}
			_ => f64::from(filter.spread()) * scale,
		})
		.sum::<f64>()
		.ceil()
}

/// 効果を1つかける。`transform` は論理ピクセルから画素への変形。
pub fn apply(pixels: &mut [u8], width: u16, height: u16, filter: &Filter, transform: Affine) {
	let spread = Spread::new(transform);
	let size = (usize::from(width), usize::from(height));

	if pixels.len() != size.0 * size.1 * PIXEL || size.0 == 0 || size.1 == 0 {
		return;
	}

	match *filter {
		Filter::Blur(sigma) => blur(pixels, size, sigma, spread),
		Filter::DropShadow { x, y, blur, color } => {
			let (across, down) = shift(transform, x, y);
			let offset = (across.round() as isize, down.round() as isize);

			shadow(pixels, size, offset, (blur, spread), color);
		}
		Filter::Matrix(matrix) => recolor(pixels, &matrix),
	}
}

/// ガウスぼかしの重みを返す。中央から両側へ `3σ` か `limit` まで並べ、合計を1にする。
fn kernel(sigma: f32, limit: usize) -> Vec<f32> {
	let radius = (3.0 * sigma).ceil().min(limit as f32) as isize;
	let mut weights: Vec<f32> = (-radius..=radius)
		.map(|step| {
			let distance = step as f32;

			(-(distance * distance) / (2.0 * sigma * sigma)).exp()
		})
		.collect();
	let total: f32 = weights.iter().sum();

	for weight in &mut weights {
		*weight /= total;
	}

	weights
}

/// 1行または1列の向きに、ガウスぼかしをかける。σ は画素の単位。
///
/// 縦に進むときは、1画素ごとに `lean` だけ横へずれた線に沿って混ぜる。横に進むときは `None`。
fn smear(
	pixels: Vec<f32>,
	(width, height): (usize, usize),
	(sigma, limit): (f32, usize),
	lean: Option<f32>,
) -> Vec<f32> {
	if !sigma.is_finite() || sigma < 0.01 {
		return pixels;
	}

	let weights = kernel(sigma, limit);
	let radius = (weights.len() / 2) as isize;
	// 混ぜる画素までの距離と重み。画素の間を読むときは、両隣に分ける。
	let steps: Vec<(isize, isize, f32)> = (weights.iter().zip(-radius..=radius))
		.flat_map(|(&weight, step)| {
			let (across, down) = match lean {
				Some(lean) => (lean * step as f32, step),
				None => (step as f32, 0),
			};
			// 極端な傾きでも、幅を超えた位置は端の画素を参照する。
			let across = across.clamp(-(width as f32), width as f32);
			let left = across.floor();
			let rest = across - left;

			[
				(left as isize, down, weight * (1.0 - rest)),
				(left as isize + 1, down, weight * rest),
			]
		})
		.filter(|(_, _, weight)| *weight > 0.0)
		.collect();
	let mut mixed = vec![0.0f32; pixels.len()];

	for y in 0..height {
		for x in 0..width {
			let mut sum = [0.0f32; PIXEL];

			for (across, down, weight) in &steps {
				let column = (x as isize + across).clamp(0, width as isize - 1) as usize;
				let row = (y as isize + down).clamp(0, height as isize - 1) as usize;
				let at = (row * width + column) * PIXEL;

				for channel in 0..PIXEL {
					sum[channel] += weight * pixels[at + channel];
				}
			}

			let at = (y * width + x) * PIXEL;

			mixed[at..at + PIXEL].copy_from_slice(&sum);
		}
	}

	mixed
}

/// 要素の座標での標準偏差が σ の、ガウスぼかしをかける。
///
/// 傾いただ円のぼかしも、傾いた線に沿ったぼかしと、残りの横のぼかしの2回で正確に求まる。
/// 大きなぼかしは、向きごとに面を縮めてからかける。
fn blur(pixels: &mut [u8], size: (usize, usize), sigma: f32, spread: Spread) {
	let lean = match spread.down > 0.0 {
		true => spread.both / spread.down,
		false => 0.0,
	};
	let across = f64::from(sigma) * (spread.across - spread.both * lean).max(0.0).sqrt();
	let down = f64::from(sigma) * spread.down.sqrt();
	let factors = (shrink::factor(across), shrink::factor(down));
	// 丸めの誤差だけの傾きでは、画素の間を読まない。傾きは縮めた面の画素で表し直す。
	let lean = match lean.abs() < 1e-6 {
		true => 0.0,
		false => (lean * factors.1 as f64 / factors.0 as f64) as f32,
	};
	// 極端な倍率でも、作業領域の余白より遠くは混ぜない。
	let limit = |factor: usize| (MAX_REACH as usize).div_ceil(factor);
	let (source, small) = shrink::reduce(pixels, size, factors);
	let sigma = shrink::remaining(across, factors.0);
	let mixed = smear(source, small, (sigma, limit(factors.0)), None);
	let sigma = shrink::remaining(down, factors.1);
	let mixed = smear(mixed, small, (sigma, limit(factors.1)), Some(lean));

	shrink::enlarge(&mixed, small, pixels, size, factors);
}

/// 内容の形をぼかしてずらした影を、内容の下に重ねる。
fn shadow(
	pixels: &mut [u8],
	(width, height): (usize, usize),
	(dx, dy): (isize, isize),
	(sigma, spread): (f32, Spread),
	color: Color,
) {
	// ずらした形が面の外なら、ぼかす元になる画素はない。巨大なずれの減算も避ける。
	if dx.unsigned_abs() >= width || dy.unsigned_abs() >= height {
		return;
	}

	let mut shape = vec![0u8; pixels.len()];

	// 影の形は、内容のアルファだけで決まる。色は後で塗る。
	for y in 0..height {
		for x in 0..width {
			let from = (x as isize - dx, y as isize - dy);

			if from.0 < 0 || from.1 < 0 || from.0 >= width as isize || from.1 >= height as isize {
				continue;
			}

			let source = (from.1 as usize * width + from.0 as usize) * PIXEL;

			shape[(y * width + x) * PIXEL + 3] = pixels[source + 3];
		}
	}

	blur(&mut shape, (width, height), sigma, spread);

	let paint =
		[color.r, color.g, color.b].map(|value| value.clamp(0.0, 1.0) * color.a.clamp(0.0, 1.0));
	let opacity = color.a.clamp(0.0, 1.0);

	for (pixel, cast) in pixels
		.as_chunks_mut::<PIXEL>()
		.0
		.iter_mut()
		.zip(shape.as_chunks::<PIXEL>().0)
	{
		let coverage = f32::from(cast[3]) / 255.0;
		let under = 1.0 - f32::from(pixel[3]) / 255.0;
		let shade = [paint[0], paint[1], paint[2], opacity].map(|value| value * coverage * 255.0);

		for channel in 0..PIXEL {
			let value = f32::from(pixel[channel]) + shade[channel] * under;

			pixel[channel] = value.round().clamp(0.0, 255.0) as u8;
		}
	}
}

/// 4行5列の行列で色を変える。アルファを外してから計算し、また掛ける。
fn recolor(pixels: &mut [u8], matrix: &[f32; 20]) {
	for pixel in pixels.as_chunks_mut::<PIXEL>().0 {
		let alpha = f32::from(pixel[3]) / 255.0;
		let input = match alpha > 0.0 {
			true => [
				f32::from(pixel[0]) / 255.0 / alpha,
				f32::from(pixel[1]) / 255.0 / alpha,
				f32::from(pixel[2]) / 255.0 / alpha,
				alpha,
			],
			false => [0.0; PIXEL],
		};
		let mut output = [0.0f32; PIXEL];

		for (row, value) in output.iter_mut().enumerate() {
			let factors = &matrix[row * 5..row * 5 + 5];

			*value = (factors[0] * input[0]
				+ factors[1] * input[1]
				+ factors[2] * input[2]
				+ factors[3] * input[3]
				+ factors[4])
				.clamp(0.0, 1.0);
		}

		let alpha = output[3];

		for channel in 0..3 {
			pixel[channel] = (output[channel] * alpha * 255.0).round() as u8;
		}

		pixel[3] = (alpha * 255.0).round() as u8;
	}
}
