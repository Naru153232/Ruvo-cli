//! 動いている画面を、描画面の上の OS のレイヤーに置く。
//!
//! 画素は命令が変わったときだけ描き、移り変わりの間は位置と濃さを差し替えるだけにする。
//! 合成は Core Animation が受け持つ。

use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::CALayer;
use ruvo_platform::{Front, Scene};
use ruvo_render_cpu::CpuRenderer;

use super::surface;

/// 手前の面の重なりの位置。重ねた OS の部品 (0) より上にする。
pub const FRONT_Z: f64 = 1000.0;

/// 切り抜くレイヤーと、その中で動かすレイヤー。手放すと画面から外す。
pub struct Moving {
	clip: Retained<CALayer>,
	content: Retained<CALayer>,
	/// `content` に置いた画素の命令。
	drawn: Option<Scene>,
}

/// 論理座標の範囲を作る。
fn frame(x: f32, y: f32, width: f32, height: f32) -> CGRect {
	CGRect::new(
		CGPoint::new(x.into(), y.into()),
		CGSize::new(width.into(), height.into()),
	)
}

impl Moving {
	/// `parent` の上に、下の画面の OS の部品 (タブバーやガラス) よりも手前のレイヤーを作る。
	/// 動いている画面は後に描くので、下の画面のすべてを覆う。
	pub fn new(parent: &CALayer) -> Self {
		let clip = CALayer::new();
		let content = CALayer::new();

		clip.setMasksToBounds(true);
		clip.addSublayer(&content);
		clip.setZPosition(FRONT_Z);
		parent.addSublayer(&clip);
		Self {
			clip,
			content,
			drawn: None,
		}
	}

	/// 次の表示で、画素を描き直す。
	pub fn forget(&mut self) {
		self.drawn = None;
	}

	/// 画素が古ければ描き、位置と濃さを合わせる。呼び出し元が [`surface::batch`] の中で呼ぶ。
	pub fn show(&mut self, renderer: &mut CpuRenderer, front: &Front) {
		if self.drawn.as_ref() != Some(&front.scene) {
			let Some(image) = surface::image(renderer, &front.scene) else {
				return;
			};

			surface::present(&self.content, &image);
			self.drawn = Some(front.scene.clone());
		}

		// 画素の境目に合わせて、文字がぼやけないようにする。
		let snap = |value: f32| (value * front.scene.scale).round() / front.scene.scale;
		let clip = front.clip;

		self.clip
			.setFrame(frame(clip.x, clip.y, clip.width, clip.height));
		self.content.setFrame(frame(
			snap(front.offset.x) - clip.x,
			snap(front.offset.y) - clip.y,
			front.scene.size.width,
			front.scene.size.height,
		));
		self.content.setOpacity(front.opacity);
	}
}

impl Drop for Moving {
	/// 画面から外す。
	fn drop(&mut self) {
		self.clip.removeFromSuperlayer();
	}
}
