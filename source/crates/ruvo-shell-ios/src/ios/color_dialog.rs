//! 色の選択を、UIKit の画面で開く。
//!
//! 画面にやめるボタンはない。閉じたときの色を、最初の普通のボタンを押した答えとして返す。

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIAdaptivePresentationControllerDelegate, UIColorPickerViewController,
	UIColorPickerViewControllerDelegate, UIPresentationController,
};
use ruvo_platform::{DialogAnswer, DialogRequest, DialogRole};

use super::control::{hex, parse_color};
use super::controller::RootController;

/// 開いている画面。代理は弱く参照されるので、一緒に持つ。
#[derive(Clone)]
pub struct ColorScreen {
	pub screen: Retained<UIColorPickerViewController>,
	_delegate: Retained<ColorDelegate>,
}

/// 結果の届け先と、答えに使うボタンの番号。
struct Target {
	controller: Weak<RootController>,
	screen: Weak<UIColorPickerViewController>,
	id: u32,
	button: usize,
}

ruvo_host_apple::guarded_class!(
	/// 閉じたことを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct ColorDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for ColorDelegate {}

	// SAFETY: 引数の型は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UIColorPickerViewControllerDelegate for ColorDelegate {
		/// 閉じるボタンで閉じた。
		#[unsafe(method(colorPickerViewControllerDidFinish:))]
		fn finished(&self, _screen: &UIColorPickerViewController) {
			self.answer();
		}
	}

	// SAFETY: 上と同じ。
	unsafe impl UIAdaptivePresentationControllerDelegate for ColorDelegate {
		/// 下へ引くか、外側を押して閉じた。両方の知らせが届いても、答えは一度だけになる。
		#[unsafe(method(presentationControllerDidDismiss:))]
		fn dismissed(&self, _presentation: &UIPresentationController) {
			self.answer();
		}
	}
);

impl ColorDelegate {
	/// 今の色を答える。
	fn answer(&self) {
		let target = self.ivars();
		let color = (target.screen.load()).and_then(|screen| hex(&screen.selectedColor()));
		let answer = color.map_or_else(DialogAnswer::default, |text| DialogAnswer {
			button: Some(target.button),
			text,
		});

		if let Some(controller) = target.controller.load() {
			controller.finish_dialog(target.id, answer);
		}
	}
}

impl ColorScreen {
	/// 画面を作る。開くのは呼び出し側が行う。
	pub fn new(owner: &RootController, request: &DialogRequest) -> Self {
		let mtm = owner.mtm();
		let screen = UIColorPickerViewController::new(mtm);
		let color = (request.input.as_ref()).and_then(|input| parse_color(&input.value));

		if let Some(color) = color {
			screen.setSelectedColor(&color);
		}

		if !request.title.is_empty() {
			screen.setTitle(Some(&NSString::from_str(&request.title)));
		}

		let button = (request.buttons.iter())
			.position(|button| button.role != DialogRole::Cancel)
			.unwrap_or_default();
		let delegate = ColorDelegate::alloc(mtm).set_ivars(Target {
			controller: Weak::from_retained(&owner.retain()),
			screen: Weak::from_retained(&screen),
			id: request.id,
			button,
		});
		// SAFETY: NSObject の init の形と一致する。
		let delegate: Retained<ColorDelegate> = unsafe { msg_send![super(delegate), init] };

		screen.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

		if let Some(presentation) = screen.presentationController() {
			// SAFETY: 代理は弱く参照され、画面と一緒に、答えるまで保持する。
			unsafe { presentation.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
		}

		Self {
			screen,
			_delegate: delegate,
		}
	}
}
