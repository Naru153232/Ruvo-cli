//! アプリが選んだステータスバー、画面の向き、自動消灯を UIKit に反映する。
//!
//! 反映の途中で UIKit が画面の大きさの変化を伝え、Engine をもう一度動かすことがある。
//! 値は必ず状態から読み、途中で変わった新しい設定を古い設定で上書きしない。

use objc2::{DefinedClass, MainThreadOnly};
use objc2_ui_kit::{UIApplication, UIInterfaceOrientationMask, UIStatusBarStyle, UIViewController};
use ruvo_platform::{ScreenOptions, ScreenOrientation, StatusBarContent};

use super::controller::RootController;

/// ステータスバーの文字の色を選ぶ。
pub fn status_bar_style(options: ScreenOptions) -> UIStatusBarStyle {
	match options.status_bar_content {
		StatusBarContent::Auto => UIStatusBarStyle::Default,
		StatusBarContent::Light => UIStatusBarStyle::LightContent,
		StatusBarContent::Dark => UIStatusBarStyle::DarkContent,
	}
}

/// 回転できる向きを選ぶ。OS に任せるときは `None` を返す。
///
/// 上下逆の縦向きは Info.plist が iPad だけに許し、iPhone では UIKit が除く。
pub fn orientations(options: ScreenOptions) -> Option<UIInterfaceOrientationMask> {
	match options.orientation {
		ScreenOrientation::Auto => None,
		ScreenOrientation::Portrait => Some(
			UIInterfaceOrientationMask::Portrait | UIInterfaceOrientationMask::PortraitUpsideDown,
		),
		ScreenOrientation::Landscape => Some(UIInterfaceOrientationMask::Landscape),
	}
}

impl RootController {
	/// 前回から変わった項目だけを UIKit に反映する。
	pub fn apply_screen(&self) {
		let options = self.ivars().screen.get();
		let previous = self.ivars().applied_screen.replace(options);

		if options == previous {
			return;
		}

		if options.keep_awake != previous.keep_awake {
			UIApplication::sharedApplication(self.mtm()).setIdleTimerDisabled(options.keep_awake);
		}

		if options.status_bar_hidden != previous.status_bar_hidden
			|| options.status_bar_content != previous.status_bar_content
		{
			self.setNeedsStatusBarAppearanceUpdate();
		}

		if options.orientation != previous.orientation {
			self.update_orientation();
		}
	}

	/// 回転できる向きが変わったことを伝える。
	fn update_orientation(&self) {
		if objc2::available!(ios = 16.0, ..) {
			self.setNeedsUpdateOfSupportedInterfaceOrientations();
		} else {
			// iOS 15 には、端末の向きに合わせ直す API しかない。
			#[allow(deprecated)]
			UIViewController::attemptRotationToDeviceOrientation(self.mtm());
		}
	}
}
