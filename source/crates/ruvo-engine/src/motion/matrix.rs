//! 2つの変形の行列の間を求める。

use std::f32::consts::{PI, TAU};

use ruvo_platform::Transform;

/// 平面の行列を、外側から順に移動、回転、ゆがみ、拡大に分けたもの。
struct Parts {
	shift: [f32; 2],
	/// ラジアン。
	angle: f32,
	/// 縦に進んだ長さに対する、横のずれ。
	skew: f32,
	scale: [f32; 2],
}

/// 行列を分ける。つぶれた行列は分けられないので `None`。手順は CSS Transforms Level 2 による。
fn split(matrix: &Transform) -> Option<Parts> {
	let [mut a, mut b, mut c, mut d, x, y] = matrix.0;
	let det = a * d - b * c;
	let mut flip = [1.0, 1.0];

	if !det.is_finite() || det.abs() < 1e-9 {
		return None;
	}

	// 裏返っていれば、対角の成分が小さい方の軸だけを反対にする。
	if det < 0.0 {
		match a < d {
			true => (flip[0], a, b) = (-1.0, -a, -b),
			false => (flip[1], c, d) = (-1.0, -c, -d),
		}
	}

	let across = a.hypot(b);

	(a, b) = (a / across, b / across);

	let along = a * c + b * d;
	let down = (c - a * along).hypot(d - b * along);

	Some(Parts {
		shift: [x, y],
		angle: b.atan2(a),
		skew: along / down,
		scale: [across * flip[0], down * flip[1]],
	})
}

/// 2つの行列の間を返す。つぶれた行列との間は作れないので、中央で切り替える。
pub fn mix_matrix(from: &Transform, to: &Transform, t: f32) -> Transform {
	let (Some(mut a), Some(mut b)) = (split(from), split(to)) else {
		return if t < 0.5 { *from } else { *to };
	};

	// 片方だけが裏返っていれば、回転に置き換える。
	if (a.scale[0] < 0.0 && b.scale[1] < 0.0) || (a.scale[1] < 0.0 && b.scale[0] < 0.0) {
		a.scale = a.scale.map(|scale| -scale);
		a.angle += if a.angle < 0.0 { PI } else { -PI };
	}

	// 近い方の向きに回す。
	if (a.angle - b.angle).abs() > PI {
		match a.angle > b.angle {
			true => a.angle -= TAU,
			false => b.angle -= TAU,
		}
	}

	let lerp = |a: f32, b: f32| a + (b - a) * t;

	Transform::translate(lerp(a.shift[0], b.shift[0]), lerp(a.shift[1], b.shift[1]))
		.then_inner(&Transform::rotate(lerp(a.angle, b.angle)))
		.then_inner(&Transform([1.0, 0.0, lerp(a.skew, b.skew), 1.0, 0.0, 0.0]))
		.then_inner(&Transform::scale(
			lerp(a.scale[0], b.scale[0]),
			lerp(a.scale[1], b.scale[1]),
		))
}
