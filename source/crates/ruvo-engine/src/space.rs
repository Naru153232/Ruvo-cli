//! 奥行きのある空間の変形と、2つの変形の間。

use ruvo_platform::{Point, Projection, Transform};

/// 4行4列の行列。CSS の `matrix3d()` と同じく、列ごとに並べる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space(pub [f32; 16]);

impl From<Transform> for Space {
	/// 平面の変形を、奥行きを変えない変形にする。
	fn from(transform: Transform) -> Self {
		let [a, b, c, d, e, f] = transform.0;

		Self([
			a, b, 0.0, 0.0, c, d, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, e, f, 0.0, 1.0,
		])
	}
}

impl Space {
	pub const IDENTITY: Self = Self([
		1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
	]);

	/// 平行移動を作る。
	pub fn translate(x: f32, y: f32, z: f32) -> Self {
		let mut space = Self::IDENTITY;

		(space.0[12], space.0[13], space.0[14]) = (x, y, z);
		space
	}

	/// 拡大縮小を作る。
	pub fn scale(x: f32, y: f32, z: f32) -> Self {
		let mut space = Self::IDENTITY;

		(space.0[0], space.0[5], space.0[10]) = (x, y, z);
		space
	}

	/// 軸のまわりの回転を作る。角度はラジアン。長さのない軸では回さない。
	pub fn rotate([x, y, z]: [f32; 3], angle: f32) -> Self {
		let length = x.hypot(y).hypot(z);

		if !(length > 0.0 && length.is_finite()) {
			return Self::IDENTITY;
		}

		let (sin, cos) = (angle / 2.0).sin_cos();
		let part = |value: f32| value / length * sin;

		Turn([part(x), part(y), part(z), cos]).space()
	}

	/// 視点を平面から離す。`strength` は距離の逆数で、0なら遠近を付けない。
	pub fn perspective(strength: f32) -> Self {
		let mut space = Self::IDENTITY;

		space.0[11] = -strength;
		space
	}

	/// `inner` を先に、`self` を後に適用する変形を返す。
	pub fn then_inner(&self, inner: &Self) -> Self {
		let mut product = [0.0; 16];

		for (index, value) in product.iter_mut().enumerate() {
			let (column, row) = (index / 4, index % 4);

			*value = (0..4)
				.map(|step| self.0[step * 4 + row] * inner.0[column * 4 + step])
				.sum();
		}

		Self(product)
	}

	/// 変形の基準になる点を、原点から `x`、`y`、`z` へ移す。
	pub fn around(&self, x: f32, y: f32, z: f32) -> Self {
		Self::translate(x, y, z)
			.then_inner(self)
			.then_inner(&Self::translate(-x, -y, -z))
	}

	/// 奥行き0の平面を、画面へ投影する変形を返す。
	pub fn flatten(&self) -> Projection {
		let m = &self.0;

		Projection([m[0], m[4], m[12], m[1], m[5], m[13], m[3], m[7], m[15]])
	}

	/// 奥行き0の平面の点を移す。3つ目は奥行きで、大きいほど手前になる。視点より手前なら `None`。
	pub fn place(&self, point: Point) -> Option<[f32; 3]> {
		let m = &self.0;
		let row = |at: usize| m[at] * point.x + m[at + 4] * point.y + m[at + 12];
		let depth = row(3);

		(depth > 0.0).then(|| [row(0) / depth, row(1) / depth, row(2) / depth])
	}

	/// 奥行き0の平面の裏側が見えるかを返す。
	pub fn shows_back(&self) -> bool {
		// 逆行列の、奥行きの成分の符号。割る前の2つの符号だけで決まる。
		self.flatten().determinant() * self.determinant() < 0.0
	}

	/// 行と列を1つずつ除いた、3行3列の行列式を返す。
	fn minor(&self, skipped_column: usize, skipped_row: usize) -> f32 {
		let mut part = [0.0; 9];
		let kept = (0..16).filter(|at| at / 4 != skipped_column && at % 4 != skipped_row);

		for (value, at) in part.iter_mut().zip(kept) {
			*value = self.0[at];
		}

		Projection(part).determinant()
	}

	/// 行列式を返す。
	fn determinant(&self) -> f32 {
		(0..4)
			.map(|column| {
				let sign = if column % 2 == 0 { 1.0 } else { -1.0 };

				sign * self.0[column * 4] * self.minor(column, 0)
			})
			.sum()
	}

	/// 逆行列を返す。つぶれていれば `None`。
	fn invert(&self) -> Option<Self> {
		let det = self.determinant();

		if !det.is_finite() || det.abs() < 1e-9 {
			return None;
		}

		let mut inverse = [0.0; 16];

		for (index, value) in inverse.iter_mut().enumerate() {
			let (column, row) = (index / 4, index % 4);
			let sign = if (column + row) % 2 == 0 { 1.0 } else { -1.0 };

			*value = sign * self.minor(row, column) / det;
		}

		Some(Self(inverse))
	}
}

/// 回転を表す四元数。4つ目が実数の部分。
#[derive(Clone, Copy)]
struct Turn([f32; 4]);

impl Turn {
	/// 互いに直角で長さ1の3つの列から作る。
	fn new([x, y, z]: [[f32; 3]; 3]) -> Self {
		let trace = x[0] + y[1] + z[2];
		// 割る値が小さくならないように、最も大きい成分から求める。
		let turn = if trace > 0.0 {
			[y[2] - z[1], z[0] - x[2], x[1] - y[0], 1.0 + trace]
		} else if x[0] > y[1] && x[0] > z[2] {
			[
				1.0 + x[0] - y[1] - z[2],
				y[0] + x[1],
				z[0] + x[2],
				y[2] - z[1],
			]
		} else if y[1] > z[2] {
			[
				y[0] + x[1],
				1.0 + y[1] - x[0] - z[2],
				z[1] + y[2],
				z[0] - x[2],
			]
		} else {
			[
				z[0] + x[2],
				z[1] + y[2],
				1.0 + z[2] - x[0] - y[1],
				x[1] - y[0],
			]
		};
		let length = turn.iter().map(|value| value * value).sum::<f32>().sqrt();

		Self(turn.map(|value| value / length))
	}

	/// 同じ速さで回る、2つの回転の間を返す。近い方の向きに回す。
	fn mix(self, to: Self, t: f32) -> Self {
		let dot: f32 = self.0.iter().zip(to.0).map(|(a, b)| a * b).sum();
		let flip = if dot < 0.0 { -1.0 } else { 1.0 };
		let angle = (dot * flip).min(1.0).acos();
		let (from, into) = match angle > 1e-4 {
			true => (
				((1.0 - t) * angle).sin() / angle.sin(),
				(t * angle).sin() / angle.sin(),
			),
			false => (1.0 - t, t),
		};
		let mut turn = self.0;

		for (value, to) in turn.iter_mut().zip(to.0) {
			*value = *value * from + to * into * flip;
		}

		Self(turn)
	}

	/// 行列にする。
	fn space(self) -> Space {
		let [x, y, z, w] = self.0;

		Space([
			1.0 - 2.0 * (y * y + z * z),
			2.0 * (x * y + z * w),
			2.0 * (x * z - y * w),
			0.0,
			2.0 * (x * y - z * w),
			1.0 - 2.0 * (x * x + z * z),
			2.0 * (y * z + x * w),
			0.0,
			2.0 * (x * z + y * w),
			2.0 * (y * z - x * w),
			1.0 - 2.0 * (x * x + y * y),
			0.0,
			0.0,
			0.0,
			0.0,
			1.0,
		])
	}
}

/// 行列を、外側から順に遠近、移動、回転、ゆがみ、拡大に分けたもの。
struct Parts {
	perspective: [f32; 4],
	shift: [f32; 3],
	turn: Turn,
	/// `xy`、`xz`、`yz` のゆがみ。
	skew: [f32; 3],
	scale: [f32; 3],
}

/// 2つのベクトルの内積を返す。
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
	a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `a` から、`b` の `by` 倍を引く。
fn without(a: [f32; 3], b: [f32; 3], by: f32) -> [f32; 3] {
	[a[0] - b[0] * by, a[1] - b[1] * by, a[2] - b[2] * by]
}

/// 行列を分ける。つぶれた行列は分けられないので `None`。手順は CSS Transforms Level 2 による。
fn split(space: &Space) -> Option<Parts> {
	let whole = space.0[15];

	if whole == 0.0 || !whole.is_finite() {
		return None;
	}

	let m = space.0.map(|value| value / whole);
	let mut solid = Space(m);

	(solid.0[3], solid.0[7], solid.0[11], solid.0[15]) = (0.0, 0.0, 0.0, 1.0);

	let inverse = solid.invert()?.0;
	let bottom = [m[3], m[7], m[11], m[15]];
	// 一番下の行を、遠近だけの行列が作る行に直す。
	let mut perspective = [0.0; 4];

	for (column, value) in perspective.iter_mut().enumerate() {
		*value = (0..4)
			.map(|step| bottom[step] * inverse[column * 4 + step])
			.sum();
	}

	let mut columns = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
	let unit = |column: [f32; 3]| {
		let length = dot(column, column).sqrt();

		(column.map(|value| value / length), length)
	};
	let mut scale = [0.0; 3];

	(columns[0], scale[0]) = unit(columns[0]);

	let mut across = dot(columns[0], columns[1]);

	(columns[1], scale[1]) = unit(without(columns[1], columns[0], across));
	across /= scale[1];

	let mut far = [dot(columns[0], columns[2]), dot(columns[1], columns[2])];
	let rest = without(columns[2], columns[0], far[0]);

	(columns[2], scale[2]) = unit(without(rest, columns[1], far[1]));
	far = far.map(|value| value / scale[2]);

	// 裏返っていれば、すべての軸を反対にする。
	if solid.determinant() < 0.0 {
		scale = scale.map(|value| -value);
		columns = columns.map(|column| column.map(|value| -value));
	}

	Some(Parts {
		perspective,
		shift: [m[12], m[13], m[14]],
		turn: Turn::new(columns),
		skew: [across, far[0], far[1]],
		scale,
	})
}

/// 2つの変形の間を返す。つぶれた行列との間は作れないので、中央で切り替える。
pub fn mix_space(from: &Space, to: &Space, t: f32) -> Space {
	let (Some(a), Some(b)) = (split(from), split(to)) else {
		return if t < 0.5 { *from } else { *to };
	};
	let lerp = |a: f32, b: f32| a + (b - a) * t;
	let mix = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|at| lerp(a[at], b[at]));
	let mut lens = Space::IDENTITY;

	for at in 0..4 {
		lens.0[at * 4 + 3] = lerp(a.perspective[at], b.perspective[at]);
	}

	let [x, y, z] = mix(a.shift, b.shift);
	let [across, far, down] = mix(a.skew, b.skew);
	let mut skew = Space::IDENTITY;

	(skew.0[4], skew.0[8], skew.0[9]) = (across, far, down);

	let [width, height, depth] = mix(a.scale, b.scale);

	lens.then_inner(&Space::translate(x, y, z))
		.then_inner(&a.turn.mix(b.turn, t).space())
		.then_inner(&skew)
		.then_inner(&Space::scale(width, height, depth))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 2つの行列の成分が、ほぼ同じかを確かめる。
	#[track_caller]
	fn assert_near(a: &Space, b: &Space) {
		// 全体を同じ数で割った行列は、同じ変形を表す。
		let mut pairs = a.0.iter().zip(b.0);
		let is_near = pairs.all(|(x, y)| (x / a.0[15] - y / b.0[15]).abs() < 1e-3);

		assert!(is_near, "{a:?}\n{b:?}");
	}

	/// 分けて組み立てた行列は元に戻り、回転の間は同じ軸のまわりの回転になる。
	#[test]
	fn mixing_follows_the_rotation() {
		let axis = [1.0, 2.0, -0.5];
		let complex = Space::perspective(0.002)
			.then_inner(&Space::translate(10.0, -5.0, 30.0))
			.then_inner(&Space::rotate(axis, 2.5))
			.then_inner(&Space::from(Transform([1.0, 0.2, 0.4, 1.0, 0.0, 0.0])))
			.then_inner(&Space::scale(2.0, -3.0, 0.5));

		assert_near(&mix_space(&complex, &complex, 0.3), &complex);
		assert_near(
			&mix_space(&Space::rotate(axis, 0.2), &Space::rotate(axis, 1.0), 0.25),
			&Space::rotate(axis, 0.4),
		);
	}

	/// 裏側は、向きだけで決まる。左右の反転は裏返しではない。
	#[test]
	fn backs_are_found() {
		let turned = |angle: f32| Space::rotate([0.0, 1.0, 0.0], angle);
		let lens = Space::perspective(0.01);

		assert!(!Space::scale(-1.0, 1.0, 1.0).shows_back());
		assert!(!turned(1.0).shows_back());
		assert!(turned(2.0).shows_back());
		assert!(lens.then_inner(&turned(2.0)).shows_back());
	}
}
