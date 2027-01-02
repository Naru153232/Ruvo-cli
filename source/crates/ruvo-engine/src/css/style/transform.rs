//! 要素の変形と、表示領域の大きさが決まった後の行列の計算。

use std::rc::Rc;

use ruvo_platform::{Point, Transform};

use super::paint::PaintStyle;
use crate::css::value::Length;
use crate::motion::mix_matrix;
use crate::space::{Space, mix_space};

#[derive(Debug, Clone, PartialEq)]
pub enum TransformOp {
	/// 横、縦、奥行きの順。
	Translate(Length, Length, f32),
	Scale(f32, f32, f32),
	/// 画面の中での回転。
	Rotate(f32),
	/// 軸のまわりの回転。
	Turn([f32; 3], f32),
	Skew(f32, f32),
	Matrix(Transform),
	Space(Space),
	/// 視点までの距離の逆数。
	Perspective(f32),
	/// 種類の違う変形の間。大きさが決まってから、行列を分けて混ぜる。
	Mix(Rc<TransformMix>),
}

/// 1つずつ混ぜられない変形の並びと、進み具合。
#[derive(Debug, Clone, PartialEq)]
pub struct TransformMix {
	pub from: Vec<TransformOp>,
	pub to: Vec<TransformOp>,
	pub at: f32,
}

impl TransformOp {
	/// 平面の中だけの変形なら、要素の大きさから行列を求める。奥行きがあれば `None`。
	fn flat(&self, width: f32, height: f32) -> Option<Transform> {
		Some(match self {
			Self::Translate(x, y, 0.0) => Transform::translate(x.resolve(width), y.resolve(height)),
			Self::Scale(x, y, 1.0) => Transform::scale(*x, *y),
			Self::Rotate(angle) => Transform::rotate(*angle),
			Self::Skew(x, y) => Transform([1.0, y.tan(), x.tan(), 1.0, 0.0, 0.0]),
			Self::Matrix(matrix) => *matrix,
			Self::Mix(mix) => {
				let whole = |ops: &[Self]| {
					ops.iter().try_fold(Transform::IDENTITY, |total, op| {
						Some(total.then_inner(&op.flat(width, height)?))
					})
				};

				mix_matrix(&whole(&mix.from)?, &whole(&mix.to)?, mix.at)
			}
			_ => return None,
		})
	}

	/// 要素の大きさから、奥行きのある行列を求める。
	fn space(&self, width: f32, height: f32) -> Space {
		if let Some(flat) = self.flat(width, height) {
			return flat.into();
		}

		match self {
			Self::Translate(x, y, z) => Space::translate(x.resolve(width), y.resolve(height), *z),
			Self::Scale(x, y, z) => Space::scale(*x, *y, *z),
			Self::Turn(axis, angle) => Space::rotate(*axis, *angle),
			Self::Space(space) => *space,
			Self::Perspective(strength) => Space::perspective(*strength),
			Self::Mix(mix) => {
				let whole = |ops: &[Self]| {
					ops.iter().fold(Space::IDENTITY, |total, op| {
						total.then_inner(&op.space(width, height))
					})
				};

				mix_space(&whole(&mix.from), &whole(&mix.to), mix.at)
			}
			// 平面の中だけの変形は、上で返している。
			Self::Rotate(_) | Self::Skew(..) | Self::Matrix(_) => Space::IDENTITY,
		}
	}
}

impl PaintStyle {
	/// 書かれた変形を、外側から順に返す。
	fn transforms(&self) -> impl Iterator<Item = &TransformOp> {
		[&self.translate, &self.rotate, &self.scale, &self.transform]
			.into_iter()
			.flatten()
	}

	/// 変形の指定があるかを返す。
	pub fn has_transform(&self) -> bool {
		self.transforms().next().is_some()
	}

	/// 中の `position: fixed` を、画面でなくこの要素に固定するかを返す。
	pub fn holds_fixed(&self) -> bool {
		self.has_transform()
			|| !self.filter.is_empty()
			|| !self.backdrop_filter.is_empty()
			|| self.perspective.is_some()
			|| self.keeps_depth
	}

	/// 平面の中だけの変形なら、要素の左上を原点とする座標で返す。奥行きがあれば `None`。
	pub fn flat_matrix(&self, width: f32, height: f32) -> Option<Transform> {
		let origin = Point {
			x: self.origin[0].resolve(width),
			y: self.origin[1].resolve(height),
		};
		let start = Transform::translate(origin.x, origin.y);
		let whole = self.transforms().try_fold(start, |total, op| {
			Some(total.then_inner(&op.flat(width, height)?))
		})?;

		Some(whole.then_inner(&Transform::translate(-origin.x, -origin.y)))
	}

	/// 大きさが決まった要素の変形を、要素の左上を原点とする空間で返す。
	pub fn space(&self, width: f32, height: f32) -> Space {
		if let Some(flat) = self.flat_matrix(width, height) {
			return flat.into();
		}

		(self.transforms())
			.fold(Space::IDENTITY, |total, op| {
				total.then_inner(&op.space(width, height))
			})
			.around(
				self.origin[0].resolve(width),
				self.origin[1].resolve(height),
				self.origin_depth,
			)
	}
}
