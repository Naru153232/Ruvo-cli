//! 角ごとに丸みの違う影の、ぼけた濃さ。
//!
//! `vello_cpu` のぼかした四角形は角の半径を1つしか取れない。ここでは、影の形を細い横の帯に分け、
//! 帯ごとのガウスぼかしを足して濃さを求める。変化はなだらかなので、標準偏差より細かい間隔で
//! 求めた濃さを画像にし、間を補って描く。

use ruvo_platform::RoundedRect;
use vello_cpu::kurbo::Affine;

use crate::shapes::shadow_reach;

/// 濃さを求める間隔と帯の太さの、標準偏差に対する割合。
const FINENESS: f64 = 1.0 / 3.0;
/// 濃さを求める点の、1つの向きの数の上限。
const MAX_POINTS: f64 = 2048.0;
/// ぼかしが届くとみなす距離の、標準偏差に対する倍率。
const REACH: f64 = 4.0;

/// 影の濃さの画像。
pub struct Mask {
	/// 左上から行ごとに並べた、0から1の濃さ。
	pub values: Vec<f32>,
	pub width: u16,
	pub height: u16,
	/// 画像の座標から、影の形と同じ座標への変形。
	pub place: Affine,
}

/// 影の形の1本の帯。`top` から `bottom` まで、`left` から `right` を塗る。
struct Band {
	top: f64,
	bottom: f64,
	left: f64,
	right: f64,
}

/// 正規分布の累積の割合を返す。誤差は1万分の1より小さい。
fn cumulative(at: f64) -> f64 {
	let distance = at.abs() / std::f64::consts::SQRT_2;
	let t = 1.0 / (1.0 + 0.470_47 * distance);
	let tail =
		t * (0.348_024_2 + t * (-0.095_879_8 + t * 0.747_855_6)) * (-distance * distance).exp()
			/ 2.0;

	match at > 0.0 {
		true => 1.0 - tail,
		false => tail,
	}
}

/// 角の丸みのために、辺から内側へ入る長さを返す。`depth` は角のある端からの距離。
fn inset((width, height): (f64, f64), depth: f64) -> f64 {
	if depth >= height || height <= 0.0 {
		return 0.0;
	}

	let up = 1.0 - depth / height;

	width * (1.0 - (1.0 - up * up).max(0.0).sqrt())
}

/// 影の形を帯に分ける。
fn bands(shape: &RoundedRect, thickness: f64) -> Vec<Band> {
	let area = shape.rect;
	let [left, top, width, height] = [area.x, area.y, area.width, area.height].map(f64::from);
	let radii = (shape.radii).map(|radius| (f64::from(radius.width), f64::from(radius.height)));
	let count = (height / thickness).ceil().clamp(1.0, MAX_POINTS * 2.0);
	let step = height / count;

	(0..count as usize)
		.map(|index| {
			let start = index as f64 * step;
			let (above, below) = (start + step / 2.0, height - start - step / 2.0);
			let from = inset(radii[0], above).max(inset(radii[3], below));
			let to = inset(radii[1], above).max(inset(radii[2], below));

			Band {
				top: top + start,
				bottom: top + start + step,
				left: left + from,
				right: left + width - to,
			}
		})
		.collect()
}

/// 標準偏差が `deviation` のぼかしをかけた影の濃さを求める。
pub fn soften(shape: &RoundedRect, deviation: f32) -> Mask {
	let shape = shape.fitted();
	let sigma = f64::from(deviation);
	let reach = shadow_reach(deviation);
	let area = shape.rect;
	let [left, top, width, height] = [area.x, area.y, area.width, area.height].map(f64::from);
	let step = (sigma * FINENESS).max((width.max(height) + reach * 2.0) / MAX_POINTS);
	let points = |length: f64| ((length + reach * 2.0) / step).ceil().max(1.0) as u16;
	let (columns, rows) = (points(width), points(height));
	let bands = bands(&shape, sigma * FINENESS);
	let radii = shape
		.radii
		.map(|radius| (f64::from(radius.width), f64::from(radius.height)));
	// 角の丸みが届かない範囲では、隣と同じ濃さになるので、計算を省く。
	let plain_columns = (
		left + radii[0].0.max(radii[3].0) + sigma * REACH,
		left + width - radii[1].0.max(radii[2].0) - sigma * REACH,
	);
	let plain_rows = (
		top + radii[0].1.max(radii[1].1) + sigma * REACH,
		top + height - radii[2].1.max(radii[3].1) - sigma * REACH,
	);
	let is_plain = |at: f64, range: (f64, f64)| at - step > range.0 && at < range.1;
	let mut values: Vec<f32> = Vec::with_capacity(usize::from(columns) * usize::from(rows));

	for row in 0..rows {
		let y = top - reach + (f64::from(row) + 0.5) * step;

		if is_plain(y, plain_rows) {
			let above = values.len() - usize::from(columns);

			values.extend_from_within(above..);
			continue;
		}

		let near: Vec<(f64, &Band)> = (bands.iter())
			.filter(|band| band.bottom > y - sigma * REACH && band.top < y + sigma * REACH)
			.map(|band| {
				let share =
					cumulative((band.bottom - y) / sigma) - cumulative((band.top - y) / sigma);

				(share, band)
			})
			.collect();

		for column in 0..columns {
			let x = left - reach + (f64::from(column) + 0.5) * step;

			if is_plain(x, plain_columns) {
				values.push(values[values.len() - 1]);
				continue;
			}

			let value: f64 = (near.iter())
				.filter(|(_, band)| band.right > band.left)
				.map(|(share, band)| {
					share
						* (cumulative((band.right - x) / sigma)
							- cumulative((band.left - x) / sigma))
				})
				.sum();

			values.push(value.clamp(0.0, 1.0) as f32);
		}
	}

	Mask {
		values,
		width: columns,
		height: rows,
		place: Affine::translate((left - reach, top - reach)) * Affine::scale(step),
	}
}
