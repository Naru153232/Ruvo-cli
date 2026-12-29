//! 平面を奥行きのある空間に置いて、画面へ投影した変形。

use crate::{Point, Rect, Transform};

/// これより視点に近い部分は描かない。視点の位置では1、視点から離れるほど大きくなる値で比べる。
const NEAR: f32 = 1e-3;
/// 別の描画面に描くときの、1辺の画素の数の上限。
const MAX_SIDE: f32 = 4096.0;
/// 別の描画面の四方に足す透明な画素の数。縁をなめらかにする。
const EDGE: f32 = 1.0;

/// 平面から平面への射影変換。行ごとに並べる。点 `(x, y)` は、`(x, y, 1)` に掛けた結果の
/// はじめの2つを、3つ目で割った位置に移る。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection(pub [f32; 9]);

impl From<Transform> for Projection {
	/// アフィン変換を、同じ結果になる射影変換にする。
	fn from(transform: Transform) -> Self {
		let [a, b, c, d, e, f] = transform.0;

		Self([a, c, e, b, d, f, 0.0, 0.0, 1.0])
	}
}

impl Projection {
	/// `inner` を先に、`self` を後に適用する変形を返す。
	pub fn then_inner(&self, inner: &Self) -> Self {
		let mut product = [0.0; 9];

		for (index, value) in product.iter_mut().enumerate() {
			let (row, column) = (index / 3, index % 3);

			*value = (0..3)
				.map(|step| self.0[row * 3 + step] * inner.0[step * 3 + column])
				.sum();
		}

		Self(product)
	}

	/// 遠近のない変形なら、アフィン変換にして返す。
	pub fn affine(&self) -> Option<Transform> {
		let [a, c, e, b, d, f, across, down, whole] = self.0;

		// 画面の大きさをかけても位置が変わらないほど小さい値は、丸めの誤差とみなす。
		(across.abs() <= whole * 1e-7 && down.abs() <= whole * 1e-7 && whole > 0.0)
			.then(|| Transform([a, b, c, d, e, f].map(|value| value / whole)))
	}

	/// 行列式を返す。
	pub fn determinant(&self) -> f32 {
		let [a, b, c, d, e, f, g, h, i] = self.0;

		a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
	}

	/// 逆変換を返す。真横から見た平面のように戻せない場合は `None`。
	pub fn invert(&self) -> Option<Self> {
		let [a, b, c, d, e, f, g, h, i] = self.0;
		let det = self.determinant();

		if !det.is_finite() || det.abs() < 1e-9 {
			return None;
		}

		let parts = [
			e * i - f * h,
			c * h - b * i,
			b * f - c * e,
			f * g - d * i,
			a * i - c * g,
			c * d - a * f,
			d * h - e * g,
			b * g - a * h,
			a * e - b * d,
		];

		Some(Self(parts.map(|part| part / det)))
	}

	/// 割る前の位置を返す。
	fn raw(&self, point: Point) -> [f32; 3] {
		let row = |at: usize| self.0[at] * point.x + self.0[at + 1] * point.y + self.0[at + 2];

		[row(0), row(3), row(6)]
	}

	/// 点を移す。視点より手前にあれば `None`。
	pub fn apply(&self, point: Point) -> Option<Point> {
		let [x, y, depth] = self.raw(point);

		(depth >= NEAR).then(|| Point {
			x: x / depth,
			y: y / depth,
		})
	}

	/// `area` のうち、視点より奥にあり、`screen` があればその中に見える部分の角を返す。
	pub fn visible(&self, area: Rect, screen: Option<Rect>) -> Vec<Point> {
		let mut shape = vec![
			Point {
				x: area.x,
				y: area.y,
			},
			Point {
				x: area.right(),
				y: area.y,
			},
			Point {
				x: area.right(),
				y: area.bottom(),
			},
			Point {
				x: area.x,
				y: area.bottom(),
			},
		];
		// 見える側で0以上になる値。どれも元の平面の位置の1次式なので、辺ごとに切り取れる。
		let sides = screen.map(|screen| {
			move |[x, y, depth]: [f32; 3]| {
				[
					x - screen.x * depth,
					screen.right() * depth - x,
					y - screen.y * depth,
					screen.bottom() * depth - y,
				]
			}
		});

		shape = clipped(&shape, |point| self.raw(point)[2] - NEAR);

		if let Some(sides) = sides {
			for side in 0..4 {
				shape = clipped(&shape, |point| sides(self.raw(point))[side]);
			}
		}

		shape
	}

	/// `area` を移した形を囲む範囲を返す。すべて視点より手前にあれば `None`。
	pub fn bounds(&self, area: Rect) -> Option<Rect> {
		let points: Vec<Point> = (self.visible(area, None).into_iter())
			.filter_map(|point| {
				let [x, y, depth] = self.raw(point);

				(depth > 0.0).then(|| Point {
					x: x / depth,
					y: y / depth,
				})
			})
			.collect();

		surround(&points)
	}

	/// 中身を平らなまま描く描画面を決める。`self` は `area` の座標から画素への変形で、`screen` は
	/// 重ねる先の画素の範囲。何も見えなければ `None`。
	pub fn sheet(&self, area: Rect, screen: Rect) -> Option<Sheet> {
		let corners = self.visible(area, Some(screen));
		let shown = surround(&corners).filter(|rect| rect.width > 0.0 && rect.height > 0.0)?;
		let mut scale = [0.0f32; 2];

		// 最も大きく見える角に、細かさを合わせる。
		for corner in &corners {
			let [x, y, depth] = self.raw(*corner);
			let depth = depth.max(NEAR);

			for (axis, scale) in scale.iter_mut().enumerate() {
				let slope = |row: usize, at: f32| {
					(self.0[row * 3 + axis] - at / depth * self.0[6 + axis]) / depth
				};

				*scale = scale.max(slope(0, x).hypot(slope(1, y)));
			}
		}

		let fit = |scale: f32, length: f32, side: f32| {
			scale.min((side * 2.0).clamp(1.0, MAX_SIDE) / length.max(1e-3))
		};
		let scale = [
			fit(scale[0], shown.width, screen.width.max(screen.height)),
			fit(scale[1], shown.height, screen.width.max(screen.height)),
		];
		let size = [shown.width * scale[0], shown.height * scale[1]]
			.map(|length| (length.ceil() + EDGE * 2.0) as u32);
		let place = Transform([
			scale[0],
			0.0,
			0.0,
			scale[1],
			EDGE - shown.x * scale[0],
			EDGE - shown.y * scale[1],
		]);

		Some(Sheet {
			size,
			place,
			matrix: self.then_inner(&place.invert()?.into()),
		})
	}
}

/// 奥行きのある中身を平らなまま描く、別の描画面。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
	/// 画素の数。
	pub size: [u32; 2],
	/// 中身の座標から、この描画面の画素への変形。
	pub place: Transform,
	/// この描画面の画素から、重ねる先の画素への変形。
	pub matrix: Projection,
}

/// 多角形のうち、`side` が0以上になる側を返す。
fn clipped(shape: &[Point], side: impl Fn(Point) -> f32) -> Vec<Point> {
	let mut result = Vec::with_capacity(shape.len() + 1);

	for (index, &to) in shape.iter().enumerate() {
		let from = shape[(index + shape.len() - 1) % shape.len()];
		let (before, after) = (side(from), side(to));

		if (before < 0.0) != (after < 0.0) {
			let at = before / (before - after);

			result.push(Point {
				x: from.x + (to.x - from.x) * at,
				y: from.y + (to.y - from.y) * at,
			});
		}

		if after >= 0.0 {
			result.push(to);
		}
	}

	result
}

/// 点を囲む四角形を返す。点がなければ `None`。
fn surround(points: &[Point]) -> Option<Rect> {
	let first = points.first()?;
	let (mut low, mut high) = (*first, *first);

	for point in points {
		low.x = low.x.min(point.x);
		low.y = low.y.min(point.y);
		high.x = high.x.max(point.x);
		high.y = high.y.max(point.y);
	}

	Some(Rect::new(low.x, low.y, high.x - low.x, high.y - low.y))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 逆変換で元の点に戻り、視点より手前の点は移せない。
	#[test]
	fn projections_can_be_undone() {
		// `perspective(100px) rotateY(60deg)` の、z を除いた行列。
		let (sin, cos) = 60f32.to_radians().sin_cos();
		let turned = Projection([cos, 0.0, 0.0, 0.0, 1.0, 0.0, sin / 100.0, 0.0, 1.0]);
		let point = Point { x: 40.0, y: 20.0 };
		let back = turned.invert().unwrap().apply(turned.apply(point).unwrap());
		let back = back.unwrap();

		assert!((back.x - 40.0).abs() < 1e-3 && (back.y - 20.0).abs() < 1e-3);
		assert_eq!(turned.apply(Point { x: -200.0, y: 0.0 }), None);
		assert!(turned.affine().is_none());
		assert_eq!(
			Projection::from(Transform::scale(2.0, 3.0)).affine(),
			Some(Transform::scale(2.0, 3.0))
		);
	}

	/// 描画面は見える部分だけを含み、大きさに上限がある。
	#[test]
	fn sheets_cover_what_is_visible() {
		let screen = Rect::new(0.0, 0.0, 100.0, 100.0);
		let area = Rect::new(-1000.0, 0.0, 2000.0, 50.0);
		let tilted = Projection([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.002, 0.0, 1.0]);
		let sheet = tilted.sheet(area, screen).unwrap();

		assert!(sheet.size[0] <= 202 && sheet.size[1] <= 202, "{sheet:?}");

		let corner = sheet.place.apply(Point { x: 50.0, y: 10.0 });
		let (direct, through) = (
			tilted.apply(Point { x: 50.0, y: 10.0 }).unwrap(),
			sheet.matrix.apply(corner).unwrap(),
		);

		assert!((direct.x - through.x).abs() < 0.01 && (direct.y - through.y).abs() < 0.01);
		assert_eq!(
			tilted.sheet(Rect::new(0.0, 200.0, 10.0, 10.0), screen),
			None
		);
	}
}
