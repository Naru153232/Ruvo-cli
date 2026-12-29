//! 後ろの一覧を動かす指を断らない SegmentedControl。

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_ui_kit::{UIGestureRecognizer, UIPanGestureRecognizer, UISegmentedControl};

use super::super::text_view::TextView;

define_class!(
	/// 描画面に付けた指の認識器を、部品の上でも始めさせる。
	// SAFETY: 上書きするメソッドは UIView の約束を守る。Drop はない。
	#[unsafe(super(UISegmentedControl))]
	#[thread_kind = MainThreadOnly]
	pub struct Segments;

	impl Segments {
		/// 認識器を始めさせてよいか。標準の部品は、後ろのビューの認識器を断る。
		#[unsafe(method(gestureRecognizerShouldBegin:))]
		fn should_begin(&self, recognizer: &UIGestureRecognizer) -> bool {
			let is_behind = recognizer.downcast_ref::<UIPanGestureRecognizer>().is_some()
				&& (recognizer.view())
					.is_some_and(|view| view.downcast_ref::<TextView>().is_some());

			if is_behind {
				return true.into();
			}

			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			unsafe { msg_send![super(self), gestureRecognizerShouldBegin: recognizer] }
		}
	}
);

impl Segments {
	/// 項目のない部品を作る。
	pub fn create(mtm: MainThreadMarker) -> Retained<UISegmentedControl> {
		let this = Self::alloc(mtm).set_ivars(());
		// SAFETY: UISegmentedControl の init の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), init] };

		Retained::into_super(this)
	}
}
