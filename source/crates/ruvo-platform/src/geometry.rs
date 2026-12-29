//! 位置、大きさ、色、変形の型。長さはすべて論理ピクセルで表す。

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
	pub x: f32,
	pub y: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Size {
	pub width: f32,
	pub height: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
	pub x: f32,
	pub y: f32,
	pub width: f32,
	pub height: f32,
}

/// 上下左右の幅。余白、枠線、セーフエリアに使う。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Insets {
	pub top: f32,
	pub right: f32,
	pub bottom: f32,
	pub left: f32,
}

/// 角丸の四角形。半径は左上から時計回りで、角ごとに横と縦の長さを持つ。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoundedRect {
	pub rect: Rect,
	pub radii: [Size; 4],
}

/// sRGBの色。各成分は0から1で、アルファは乗算していない。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Color {
	pub r: f32,
	pub g: f32,
	pub b: f32,
	pub a: f32,
}

/// 2次元のアフィン変換。`[a, b, c, d, e, f]` はCSSの `matrix()` と同じ並び。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform(pub [f32; 6]);

impl Rect {
	/// 位置と大きさから作る。
	pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
		Self {
			x,
			y,
			width,
			height,
		}
	}

	/// 右端のx座標を返す。
	pub fn right(&self) -> f32 {
		self.x + self.width
	}

	/// 下端のy座標を返す。
	pub fn bottom(&self) -> f32 {
		self.y + self.height
	}

	/// 点を含むかを返す。右端と下端は含まない。
	pub fn contains(&self, point: Point) -> bool {
		point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
	}

	/// 内側へ縮める。幅と高さは負にならない。
	pub fn inset(&self, by: Insets) -> Self {
		Self {
			x: self.x + by.left,
			y: self.y + by.top,
			width: (self.width - by.left - by.right).max(0.0),
			height: (self.height - by.top - by.bottom).max(0.0),
		}
	}

	/// 平行移動する。
	pub fn offset(&self, x: f32, y: f32) -> Self {
		Self {
			x: self.x + x,
			y: self.y + y,
			..*self
		}
	}

	/// 重なる部分を返す。重ならなければ大きさは0になる。
	pub fn intersect(&self, other: &Self) -> Self {
		let x = self.x.max(other.x);
		let y = self.y.max(other.y);

		Self {
			x,
			y,
			width: (self.right().min(other.right()) - x).max(0.0),
			height: (self.bottom().min(other.bottom()) - y).max(0.0),
		}
	}
}

impl From<Rect> for RoundedRect {
	/// 角丸のない四角形にする。
	fn from(rect: Rect) -> Self {
		Self {
			rect,
			radii: [Size::default(); 4],
		}
	}
}

impl RoundedRect {
	/// すべての角を、同じ半径の円の弧にする。
	pub fn even(rect: Rect, radius: f32) -> Self {
		let radius = Size {
			width: radius,
			height: radius,
		};

		Self {
			rect,
			radii: [radius; 4],
		}
	}

	/// 隣り合う角の弧が重ならないように、すべての半径を同じ割合で縮める。
	pub fn fitted(mut self) -> Self {
		let [a, b, c, d] = self.radii;
		let Rect { width, height, .. } = self.rect;
		let fit = |sum: f32, side: f32| if sum > side { side / sum } else { 1.0 };
		let factor = fit(a.width + b.width, width)
			.min(fit(b.height + c.height, height))
			.min(fit(c.width + d.width, width))
			.min(fit(d.height + a.height, height));

		if factor < 1.0 {
			self.radii = self.radii.map(|radius| Size {
				width: radius.width * factor,
				height: radius.height * factor,
			});
		}

		self
	}

	/// 角が1つも丸くないかを返す。
	pub fn is_sharp(&self) -> bool {
		(self.radii.iter()).all(|radius| radius.width <= 0.0 || radius.height <= 0.0)
	}

	/// 点を含むかを返す。丸めた角の外、右端、下端は含まない。
	pub fn contains(&self, point: Point) -> bool {
		if !self.rect.contains(point) {
			return false;
		}

		let left = point.x - self.rect.x;
		let top = point.y - self.rect.y;
		let right = self.rect.right() - point.x;
		let bottom = self.rect.bottom() - point.y;
		// 角ごとに、点から縦と横の辺までの距離を並べる。
		let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];

		(self.radii.iter().zip(corners)).all(|(radius, (across, down))| {
			if across >= radius.width || down >= radius.height {
				return true;
			}

			let x = 1.0 - across / radius.width;
			let y = 1.0 - down / radius.height;

			x * x + y * y <= 1.0
		})
	}
}

impl Color {
	pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);
	pub const BLACK: Self = Self::rgba(0.0, 0.0, 0.0, 1.0);
	pub const WHITE: Self = Self::rgba(1.0, 1.0, 1.0, 1.0);

	/// 成分から作る。
	pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
		Self { r, g, b, a }
	}

	/// 8ビットの成分から作る。
	pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
		let unit = |value: u8| f32::from(value) / 255.0;

		Self::rgba(unit(r), unit(g), unit(b), unit(a))
	}

	/// 8ビットの成分に直す。範囲外の値は丸める。
	pub fn to_rgba8(self) -> [u8; 4] {
		[self.r, self.g, self.b, self.a].map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
	}

	/// 完全に透明かを返す。
	pub fn is_transparent(self) -> bool {
		self.a <= 0.0
	}
}

impl Default for Transform {
	/// 何も変えない変形を返す。
	fn default() -> Self {
		Self::IDENTITY
	}
}

impl Transform {
	pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

	/// 平行移動を作る。
	pub fn translate(x: f32, y: f32) -> Self {
		Self([1.0, 0.0, 0.0, 1.0, x, y])
	}

	/// 拡大縮小を作る。
	pub fn scale(x: f32, y: f32) -> Self {
		Self([x, 0.0, 0.0, y, 0.0, 0.0])
	}

	/// 回転を作る。角度はラジアン。
	pub fn rotate(angle: f32) -> Self {
		let (sin, cos) = angle.sin_cos();

		Self([cos, sin, -sin, cos, 0.0, 0.0])
	}

	/// `inner` を先に、`self` を後に適用する変形を返す。
	pub fn then_inner(&self, inner: &Self) -> Self {
		let [a, b, c, d, e, f] = self.0;
		let [g, h, i, j, k, l] = inner.0;

		Self([
			a * g + c * h,
			b * g + d * h,
			a * i + c * j,
			b * i + d * j,
			a * k + c * l + e,
			b * k + d * l + f,
		])
	}

	/// 点を変形する。
	pub fn apply(&self, point: Point) -> Point {
		let [a, b, c, d, e, f] = self.0;

		Point {
			x: a * point.x + c * point.y + e,
			y: b * point.x + d * point.y + f,
		}
	}

	/// 逆変換を返す。`scale(0)` のように戻せない場合は `None`。
	pub fn invert(&self) -> Option<Self> {
		let [a, b, c, d, e, f] = self.0;
		let det = a * d - b * c;

		if det.abs() < 1e-9 {
			return None;
		}

		Some(Self([
			d / det,
			-b / det,
			-c / det,
			a / det,
			(c * f - d * e) / det,
			(b * e - a * f) / det,
		]))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// だ円の角の外側の点を、含まないと判定することを確認する。
	#[test]
	fn rounded_rects_exclude_their_corners() {
		let mut shape = RoundedRect::from(Rect::new(10.0, 10.0, 100.0, 40.0));
		let contains = |shape: &RoundedRect, x, y| shape.contains(Point { x, y });

		assert!(contains(&shape, 10.0, 10.0));
		assert!(!contains(&shape, 110.0, 20.0));

		shape.radii[1] = Size {
			width: 40.0,
			height: 20.0,
		};
		assert!(contains(&shape, 11.0, 11.0));
		assert!(!contains(&shape, 105.0, 13.0));
		assert!(contains(&shape, 80.0, 13.0));
		assert!(contains(&shape, 109.0, 29.0));
	}

	/// 逆変換をかけると元の点に戻ることを確認する。
	#[test]
	fn inverse_undoes_a_transform() {
		let transform = Transform::translate(10.0, 5.0)
			.then_inner(&Transform::rotate(0.5))
			.then_inner(&Transform::scale(2.0, 3.0));
		let point = Point { x: 7.0, y: -2.0 };
		let back = transform.invert().unwrap().apply(transform.apply(point));

		assert!((back.x - point.x).abs() < 1e-3 && (back.y - point.y).abs() < 1e-3);
		assert_eq!(Transform::scale(0.0, 1.0).invert(), None);
	}
}
