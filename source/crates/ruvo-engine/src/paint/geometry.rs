//! 描画命令を先頭から追い、今の座標変換と画面上の切り抜きを求める。

use ruvo_platform::{Command, Projection, Rect, Transform};

use super::extent::path_bounds;
use super::overlay::bounds;

/// 変形の合成順と、切り抜いた時点の座標は、描画範囲と重なりの判定で共通にする。
#[derive(Default)]
pub(super) struct Geometry {
	transforms: Vec<Projection>,
	clips: Vec<Rect>,
}

impl Geometry {
	/// 要素の座標から、描いている面の座標への変形を返す。
	pub(super) fn transform(&self) -> Projection {
		self.transforms
			.last()
			.copied()
			.unwrap_or_else(|| Transform::IDENTITY.into())
	}

	/// 打ち消し合う変形でも、閉じる前の位置に命令を挿入するかどうかは区別する。
	pub(super) fn transformed(&self) -> bool {
		!self.transforms.is_empty()
	}

	/// 現在の変形と、外から掛かっている切り抜きを順に適用する。
	pub(super) fn visible(&self, rect: Rect) -> Rect {
		let rect = bounds(&self.transform(), rect);

		self.clips
			.last()
			.map_or(rect, |outer| outer.intersect(&rect))
	}

	/// 変形は内側から掛ける。切り抜きは開いたときの画面上の範囲を保つ。
	pub(super) fn update(&mut self, command: &Command) {
		match command {
			Command::PushTransform(inner) => {
				self.transforms
					.push(self.transform().then_inner(&(*inner).into()));
			}
			Command::PushProjection { matrix, .. } => {
				self.transforms.push(self.transform().then_inner(matrix));
			}
			Command::PopTransform | Command::PopProjection => {
				self.transforms.pop();
			}
			Command::PushClip(shape) => {
				self.clips.push(self.visible(shape.rect));
			}
			Command::PushClipPath { path, .. } => {
				self.clips.push(self.visible(path_bounds(path, 0.0)));
			}
			Command::PopClip => {
				self.clips.pop();
			}
			_ => {}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 先に開いた切り抜きは、内側の射影や変形を閉じても同じ位置に残る。
	#[test]
	fn nested_clips_use_the_projection_at_the_time_of_opening() {
		let mut geometry = Geometry::default();
		let rect = Rect::new(0.0, 0.0, 20.0, 20.0);

		geometry.update(&Command::PushTransform(Transform::translate(10.0, 4.0)));
		assert!(geometry.transformed());
		geometry.update(&Command::PushClip(rect.into()));
		geometry.update(&Command::PushProjection {
			area: rect,
			matrix: Transform::scale(2.0, 3.0).into(),
		});
		geometry.update(&Command::PushClip(Rect::new(5.0, 2.0, 20.0, 20.0).into()));
		assert_eq!(geometry.visible(rect), Rect::new(20.0, 10.0, 10.0, 14.0));

		geometry.update(&Command::PopClip);
		geometry.update(&Command::PopProjection);
		assert!(geometry.transformed());
		assert_eq!(geometry.visible(rect), rect.offset(10.0, 4.0));

		geometry.update(&Command::PopClip);
		geometry.update(&Command::PopTransform);
		assert!(!geometry.transformed());
		assert_eq!(geometry.visible(rect), rect);
	}
}
