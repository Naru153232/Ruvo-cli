//! アプリの Win32 の UI 部品を、描画面の上の要素の位置に置く。

use std::collections::HashMap;

use ruvo_desktop::ViewHandle;
use ruvo_platform::{NodeId, Overlay, OverlayContent, Rect};

use super::window::Window;

/// 要素ごとの部品。
#[derive(Default)]
pub struct Views {
	shown: HashMap<NodeId, ViewHandle>,
}

/// 論理ピクセルを画素にする。
fn pixels(rect: Rect, scale: f32) -> [i32; 4] {
	let at = |value: f32| (value * scale).round() as i32;

	[at(rect.x), at(rect.y), at(rect.width), at(rect.height)]
}

impl Window {
	/// 一覧に合わせて部品を作り、動かし、外す。Engine を借りていないときに呼ぶ。
	pub fn apply_overlays(&self, overlays: &[Overlay]) {
		let scale = self.scale();
		let parent = self.handle.get().0 as isize;
		let mut old = std::mem::take(&mut self.views.borrow_mut().shown);
		let mut next = HashMap::new();

		for overlay in overlays {
			let OverlayContent::Native { module, data, .. } = &overlay.content else {
				continue;
			};
			let Some(view) = old
				.remove(&overlay.node)
				.or_else(|| ViewHandle::create(module, parent))
			else {
				continue;
			};
			let clip = pixels(overlay.clip, scale);
			let frame = pixels(overlay.frame, scale);
			let inner = [frame[0] - clip[0], frame[1] - clip[1], frame[2], frame[3]];

			view.update(data);
			view.place(clip, inner, overlay.visible);
			next.insert(overlay.node, view);
		}

		// 残ったものは、ここで破棄して外す。
		drop(old);
		self.views.borrow_mut().shown = next;
	}
}
