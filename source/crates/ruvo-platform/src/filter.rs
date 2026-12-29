//! `filter` と `backdrop-filter` の1つの効果。長さは論理ピクセルで表す。

use crate::Color;

/// 描いた内容にかける効果。並んだ順にかける。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filter {
	/// ガウスぼかし。値は標準偏差。
	Blur(f32),
	/// 内容の形をした影を、内容の下に描く。`blur` は標準偏差。
	/// `box-shadow` のぼかしと違い、CSS の値をそのまま使う。
	DropShadow {
		x: f32,
		y: f32,
		blur: f32,
		color: Color,
	},
	/// 4行5列の色の行列。行ごとに R、G、B、A を作る。
	/// アルファを掛けていない 0 から 1 の色を使い、5列目は足す値。
	Matrix([f32; 20]),
}

impl Filter {
	/// 効果によって、内容の外側へ広がる最大の長さを返す。
	pub fn spread(&self) -> f32 {
		match *self {
			Self::Blur(sigma) => 3.0 * sigma,
			Self::DropShadow { x, y, blur, .. } => 3.0 * blur + x.abs().max(y.abs()),
			Self::Matrix(_) => 0.0,
		}
	}
}
