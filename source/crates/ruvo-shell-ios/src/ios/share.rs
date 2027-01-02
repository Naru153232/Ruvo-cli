//! OS の共有画面を開き、共有したか閉じたかを Engine に返す。

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::{
	UIActivityItemSource, UIActivityType, UIActivityViewController, UIPopoverArrowDirection,
};
use ruvo_platform::{DeviceError, ServiceReply, ShareContent};

use super::controller::RootController;

/// 開いている共有画面と、結果を返す番号。
pub struct Sharing {
	token: u64,
	screen: Retained<UIActivityViewController>,
}

/// 共有する一件と、メールなどが件名に使う題名。
struct Item {
	value: Retained<AnyObject>,
	title: Retained<NSString>,
}

ruvo_host_apple::guarded_class!(
	/// 共有先に、内容と題名を分けて渡す。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Item]
	struct ItemSource;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for ItemSource {}

	// SAFETY: 引数と戻り値の型は UIKit の宣言に合わせた。引数は保持しない。
	unsafe impl UIActivityItemSource for ItemSource {
		/// 共有先を並べるための仮の値。実際と同じ値を使う。
		#[unsafe(method_id(activityViewControllerPlaceholderItem:))]
		fn placeholder(&self, _screen: &UIActivityViewController) -> Retained<AnyObject> {
			on_panic!(NSString::new().into());
			self.ivars().value.clone()
		}

		/// 選ばれた共有先に渡す値。
		#[unsafe(method_id(activityViewController:itemForActivityType:))]
		fn item(
			&self,
			_screen: &UIActivityViewController,
			_kind: Option<&UIActivityType>,
		) -> Option<Retained<AnyObject>> {
			Some(self.ivars().value.clone())
		}

		/// 件名を使う共有先に渡す題名。なければ空。
		#[unsafe(method_id(activityViewController:subjectForActivityType:))]
		fn subject(
			&self,
			_screen: &UIActivityViewController,
			_kind: Option<&UIActivityType>,
		) -> Retained<NSString> {
			self.ivars().title.clone()
		}
	}
);

impl RootController {
	/// 共有画面を開く。撮影などの画面が残っていれば断る。
	pub fn open_share(&self, token: u64, content: &ShareContent) {
		if self.ivars().share.borrow().is_some() || self.presentedViewController().is_some() {
			return self.service_result(token, Err(DeviceError::Busy));
		}

		let Some(items) = self.share_items(content) else {
			return self.service_result(token, Err(DeviceError::Invalid));
		};
		// SAFETY: 並べた値はすべて UIActivityItemSource を実装する。メインスレッドで作る。
		let screen = unsafe {
			UIActivityViewController::initWithActivityItems_applicationActivities(
				UIActivityViewController::alloc(self.mtm()),
				&items,
				None,
			)
		};
		let controller = Weak::from_retained(&self.retain());
		let done = RcBlock::new(
			move |_kind: *mut UIActivityType,
			      completed: Bool,
			      _items: *mut NSArray,
			      error: *mut NSError| {
				ruvo_host_apple::callback(|| {
					if let Some(controller) = controller.load() {
						controller.close_share(if completed.as_bool() {
							Ok(ServiceReply::Done)
						} else if error.is_null() {
							Err(DeviceError::Cancelled)
						} else {
							Err(DeviceError::Io)
						});
					}
				});
			},
		);

		// SAFETY: block は OS がコピーして持ち、メインスレッドで呼ぶ。引数の型は宣言に合わせた。
		unsafe { screen.setCompletionWithItemsHandler(RcBlock::as_ptr(&done)) };

		// iPad では吹き出しになり、出す場所がなければ OS がアプリを終了させる。
		if let Some(popover) = screen.popoverPresentationController() {
			let view = self.text_view();
			let size = view.bounds().size;
			let center = CGPoint::new(size.width / 2.0, size.height / 2.0);

			popover.setSourceView(Some(view));
			popover.setSourceRect(CGRect::new(center, CGSize::new(1.0, 1.0)));
			popover.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
		}

		*self.ivars().share.borrow_mut() = Some(Sharing {
			token,
			screen: screen.clone(),
		});
		self.presentViewController_animated_completion(&screen, true, None);
	}

	/// 文字とリンクを別々の値として並べる。リンクを読めなければ None。
	fn share_items(&self, content: &ShareContent) -> Option<Retained<NSArray>> {
		let title = NSString::from_str(&content.title);
		let mut values: Vec<Retained<AnyObject>> = Vec::new();

		if !content.text.is_empty() {
			values.push(NSString::from_str(&content.text).into());
		}

		if !content.url.is_empty() {
			values.push(NSURL::URLWithString(&NSString::from_str(&content.url))?.into());
		}

		let items: Vec<Retained<AnyObject>> = values
			.into_iter()
			.map(|value| {
				let this = ItemSource::alloc(self.mtm()).set_ivars(Item {
					value,
					title: title.clone(),
				});
				// SAFETY: NSObject の init の形と一致する。
				let source: Retained<ItemSource> = unsafe { msg_send![super(this), init] };

				source.into()
			})
			.collect();

		Some(NSArray::from_retained_slice(&items))
	}

	/// 結果を一度だけ返し、まだ残っている共有画面を閉じる。
	fn close_share(&self, result: Result<ServiceReply, DeviceError>) {
		let Some(sharing) = self.ivars().share.take() else {
			return;
		};

		// 共有先の画面だけを閉じたときは、一覧が残っていることがある。
		if sharing.screen.presentingViewController().is_some() && !sharing.screen.isBeingDismissed()
		{
			sharing
				.screen
				.dismissViewControllerAnimated_completion(true, None);
		}

		self.restore_input();
		self.service_result(sharing.token, result);
	}

	/// 中止した共有の画面を閉じる。結果は Engine が既に捨てている。
	pub fn cancel_share(&self, token: u64) {
		let open = self.ivars().share.borrow().as_ref().map(|item| item.token);

		if open == Some(token) {
			self.close_share(Err(DeviceError::Cancelled));
		}
	}

	/// 画面の破棄に合わせて閉じる。結果は返さない。
	pub fn abandon_share(&self) {
		if let Some(sharing) = self.ivars().share.take() {
			sharing
				.screen
				.dismissViewControllerAnimated_completion(false, None);
		}
	}
}
