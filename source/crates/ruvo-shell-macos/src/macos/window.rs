//! アプリが決めた、ウィンドウの題名、大きさ、全画面を反映する。

use objc2::DefinedClass;
use objc2_app_kit::NSWindowStyleMask;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use ruvo_platform::{Size, WindowOptions};

use super::app::{MIN_SIZE, app_name};
use super::view::HostView;

impl HostView {
	/// 前の設定から変わった項目だけを反映し、利用者が後で変えたものは戻さない。
	pub fn set_window(&self, next: WindowOptions) {
		let Some(window) = self.window() else {
			return;
		};
		let before = self.ivars().window.replace(next.clone());
		let is_fullscreen = window.styleMask().contains(NSWindowStyleMask::FullScreen);

		if next.title != before.title {
			let title = next.title.unwrap_or_else(app_name);

			window.setTitle(&NSString::from_str(&title));
		}

		// 全画面の間に大きさを変えると、画面との間に隙間ができる。
		if let Some(size) = next
			.size
			.filter(|_| next.size != before.size && !is_fullscreen)
		{
			self.resize_window(size);
		}

		if next.fullscreen != before.fullscreen && next.fullscreen != is_fullscreen {
			window.toggleFullScreen(None);
		}
	}

	/// 中心を保って中身の大きさを変える。画面に入りきらない分は、AppKit の規則で直す。
	fn resize_window(&self, size: Size) {
		let Some(window) = self.window() else {
			return;
		};
		let old = window.frame();
		let content = NSSize::new(
			f64::from(size.width).max(MIN_SIZE.width),
			f64::from(size.height).max(MIN_SIZE.height),
		);
		let mut frame = window.frameRectForContentRect(NSRect::new(NSPoint::ZERO, content));

		frame.origin.x = old.origin.x + (old.size.width - frame.size.width) / 2.0;
		frame.origin.y = old.origin.y + (old.size.height - frame.size.height) / 2.0;
		let frame = window.constrainFrameRect_toScreen(frame, window.screen().as_deref());

		window.setFrame_display(frame, true);
	}
}
