//! 重ねた部品の入力を、下の描画面に渡さないビュー。

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSObjectProtocol, NSSet};
use objc2_ui_kit::{UIEvent, UIPress, UIPressesEvent, UITouch, UIView};
use ruvo_platform::ControlKind;

ruvo_host_apple::guarded_class!(
	/// 部品を切り抜くビュー。
	///
	/// UIControl でないビューは、使わなかったタッチを親へ渡す。親の描画面に届くと、部品の下にある
	/// Ruvo の要素も押されてしまう。検索欄に打った物理キーも、画面のショートカットにしない。
	// SAFETY: 上書きするメソッドは UIResponder の約束を守る。Drop はない。
	#[unsafe(super(UIView))]
	#[thread_kind = MainThreadOnly]
	#[ivars = ControlKind]
	pub struct TouchGuard;

	// SAFETY: 継承した UIView が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for TouchGuard {}

	// 親へ渡さないため、タッチのメソッドは super を呼ばない。UIKit は、タッチの4つをそろえて
	// 上書きするよう求める。
	impl TouchGuard {
		/// 指が触れた。
		#[unsafe(method(touchesBegan:withEvent:))]
		fn touches_began(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {}

		/// 指が動いた。
		#[unsafe(method(touchesMoved:withEvent:))]
		fn touches_moved(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {}

		/// 指が離れた。
		#[unsafe(method(touchesEnded:withEvent:))]
		fn touches_ended(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {}

		/// システムのジェスチャーなどに取られた。
		#[unsafe(method(touchesCancelled:withEvent:))]
		fn touches_cancelled(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {}

		/// キーが押された。離した知らせは、描画面で押したまま移ったキーのために渡す。
		///
		/// 押した知らせをここで止めると、UIKit は欄に文字を入れない。画面のショートカットにしない
		/// よう、描画面と画面の管理を飛ばして、ウィンドウに渡す。
		#[unsafe(method(pressesBegan:withEvent:))]
		fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
			if let Some(window) = self.window() {
				window.pressesBegan_withEvent(presses, event);
			}
		}
	}
);

impl TouchGuard {
	/// 操作を受ける部品の種類を覚える。同じ切り抜きを使い続ける間は種類も変わらない。
	pub fn new(mtm: MainThreadMarker, kind: ControlKind) -> Retained<Self> {
		let this = Self::alloc(mtm).set_ivars(kind);

		// SAFETY: UIView の initWithFrame: の形と一致する。
		unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
	}
}
