//! 画面の状態を AppKit から読む。
//!
//! 主な機能
//! - 大きさ、倍率、配色、動きを減らす設定、コントラストを上げる設定の読み取り
//!
//! macOS にはアプリ共通の文字サイズの倍率がないので、`font_scale` は1のままにする。

use objc2_app_kit::{
	NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSWorkspace,
};
use objc2_foundation::NSArray;
use ruvo_platform::{ColorScheme, Viewport};

use super::view::HostView;

impl HostView {
	/// 今の画面の状態を返す。ウィンドウに入っていないか、大きさがなければ `None`。
	pub fn read_viewport(&self) -> Option<Viewport> {
		let (size, window) = (self.bounds().size, self.window()?);

		if size.width < 1.0 || size.height < 1.0 {
			return None;
		}

		let mut viewport = Viewport::new(
			size.width as f32,
			size.height as f32,
			window.backingScaleFactor() as f32,
		);

		if self.is_dark() {
			viewport.color_scheme = ColorScheme::Dark;
		}

		let workspace = NSWorkspace::sharedWorkspace();

		viewport.reduced_motion = workspace.accessibilityDisplayShouldReduceMotion();
		viewport.high_contrast = workspace.accessibilityDisplayShouldIncreaseContrast();
		viewport.reduced_transparency = workspace.accessibilityDisplayShouldReduceTransparency();
		Some(viewport)
	}

	/// ダークモードで表示しているかを返す。
	fn is_dark(&self) -> bool {
		// SAFETY: どちらも AppKit が用意する定数で、変更されない。
		let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
		let names = NSArray::from_slice(&[light, dark]);

		self.effectiveAppearance()
			.bestMatchFromAppearancesWithNames(&names)
			.is_some_and(|name| *name == *dark)
	}
}
