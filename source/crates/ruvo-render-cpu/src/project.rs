//! 平らなまま描いた画素を、奥行きのある平面として画面へ写す。

use ruvo_platform::{Point, Projection, Rect, Sheet};
use vello_cpu::kurbo::Affine;

use crate::PIXEL;
use crate::bounds::Area;

/// 1画素の中で読む位置。縦横に2つずつ取り、縁と縮んだ部分をなめらかにする。
const SAMPLES: [f32; 2] = [0.25, 0.75];

/// 中身を描く画素の座標から、重ねる先の画素への変形を返す。
pub fn placed(transform: Affine, matrix: &Projection) -> Projection {
	let coeffs = transform.as_coeffs().map(|value| value as f32);

	Projection::from(ruvo_platform::Transform(coeffs)).then_inner(matrix)
}

/// 平面が触れる画素を返す。
pub fn touched(matrix: &Projection, area: Rect, limit: Area) -> Area {
	let screen = screen_of(limit);
	let Some(shape) = matrix.bounds(area) else {
		return Area::default();
	};
	let shape = shape.intersect(&screen);

	if shape.width <= 0.0 || shape.height <= 0.0 {
		return Area::default();
	}

	Area {
		left: shape.x.floor() as u16,
		top: shape.y.floor() as u16,
		right: shape.right().ceil() as u16,
		bottom: shape.bottom().ceil() as u16,
	}
	.widen(1)
	.intersect(&limit)
}

/// 画素の範囲を、四角形にする。
pub fn screen_of(area: Area) -> Rect {
	Rect::new(
		area.left.into(),
		area.top.into(),
		area.width().into(),
		area.height().into(),
	)
}

/// `sheet` に描いた画素を写し、`area` の画素を返す。
pub fn project(pixels: &[u8], sheet: &Sheet, area: Area) -> Vec<u8> {
	let mut target = vec![0; area.pixels() * PIXEL];
	let Some(back) = sheet.matrix.invert() else {
		return target;
	};
	let width = usize::from(area.width());

	for (index, pixel) in target.as_chunks_mut::<PIXEL>().0.iter_mut().enumerate() {
		let left = f32::from(area.left) + (index % width) as f32;
		let top = f32::from(area.top) + (index / width) as f32;
		let mut sum = [0.0f32; PIXEL];

		for down in SAMPLES {
			for across in SAMPLES {
				let at = Point {
					x: left + across,
					y: top + down,
				};

				// 戻した位置が視点より手前なら、その向きには何も見えない。
				let source = back
					.apply(at)
					.filter(|at| sheet.matrix.apply(*at).is_some());

				if let Some(at) = source {
					read(pixels, sheet.size, at, &mut sum);
				}
			}
		}

		for (value, sum) in pixel.iter_mut().zip(sum) {
			*value = (sum / 4.0).round() as u8;
		}
	}

	target
}

/// 周りの4つの画素の間を補って読み、`sum` に足す。範囲の外は透明とみなす。
fn read(pixels: &[u8], [width, height]: [u32; 2], at: Point, sum: &mut [f32; PIXEL]) {
	let (x, y) = (at.x - 0.5, at.y - 0.5);
	let (left, top) = (x.floor(), y.floor());
	let (across, down) = (x - left, y - top);

	for (row, share) in [(top, 1.0 - down), (top + 1.0, down)] {
		for (column, weight) in [(left, share * (1.0 - across)), (left + 1.0, share * across)] {
			let is_inside =
				column >= 0.0 && row >= 0.0 && column < width as f32 && row < height as f32;

			if !is_inside {
				continue;
			}

			let start = (row as usize * width as usize + column as usize) * PIXEL;

			for (sum, value) in sum.iter_mut().zip(&pixels[start..start + PIXEL]) {
				*sum += weight * f32::from(*value);
			}
		}
	}
}
