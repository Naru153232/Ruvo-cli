//! メニューがまだ外れていないために UIKit が断った表示と退場を、閉じ終えた知らせでやり直す。
//!
//! 画面は別に覚えない。断られた印はシートとダイアログの状態に持たせるので、置き換えや取り消しで
//! 一緒に消える。下へ払うなどで閉じた画面には印がなく、出し直さない。決まった時間は待たない。

use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Weak;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_ui_kit::UIViewController;

use super::controller::RootController;
use super::dialog::is_menu;
use super::timing;

/// この画面の上に、UIKit のメニューがまだ残っているか。
pub(super) fn holds_menu(screen: &UIViewController) -> bool {
	screen
		.presentedViewController()
		.is_some_and(|child| is_menu(&child))
}

impl RootController {
	/// 出し直しを待つ表示があるか。
	fn has_refused(&self) -> bool {
		self.has_refused_sheet() || self.refused_dialog().is_some()
	}

	/// この画面の依頼に、出し直しを待つかを記録する。
	fn set_refused(&self, screen: &UIViewController, refused: bool) {
		self.set_sheet_refused(screen, refused);
		self.set_dialog_refused(screen, refused);
	}

	/// 手前の画面の上に出す。出せたかを返す。
	///
	/// 先に断られた画面があるときは、順番を保つため、ここでは出さない。`retried` はやり直しの
	/// 呼び出しで、出し終えたら呼ぶ処理を渡す。
	pub(super) fn present_screen(
		&self,
		screen: &UIViewController,
		animated: bool,
		retried: Option<&DynBlock<dyn Fn()>>,
	) -> bool {
		if retried.is_none() && self.has_refused() {
			self.set_refused(screen, true);
			self.retry_blocked_later();
			return false;
		}

		let top = self.top_screen();

		top.presentViewController_animated_completion(screen, animated, retried);

		// UIKit は、受け付けた表示の親をこの呼び出しの中で設定する。
		let shown = screen.presentingViewController().is_some();
		// やり直しが別の理由で出せなくても、次の知らせまで依頼を残す。
		let refused = !shown && (retried.is_some() || holds_menu(&top));

		self.set_refused(screen, refused);

		if refused {
			timing::mark("present refused by menu");
		}

		shown
	}

	/// 完了の知らせの処理を抜けてから、断られた表示と退場をやり直す。
	pub(super) fn retry_blocked_later(&self) {
		if !self.has_refused() && !self.has_stuck_sheet() && !self.has_lost_leave() {
			return;
		}

		let owner = MainThreadBound::new(Weak::from_retained(&self.retain()), self.mtm());

		DispatchQueue::main().exec_async(move || {
			ruvo_host_apple::callback(|| {
				if let Some(mtm) = MainThreadMarker::new()
					&& let Some(owner) = owner.get(mtm).load()
				{
					owner.in_order(Self::present_blocked);
				}
			});
		});
	}

	/// 止まった退場を先に進め、次にシートを下から順に、その後でダイアログを一つ出す。
	fn present_blocked(&self) {
		self.finish_lost_leave();

		// 退場を頼み直した回は、ほかの画面を出さない。完了の知らせで続きを出す。
		if self.retry_stuck_sheet() || self.has_leaving_sheet() {
			return;
		}

		// 表示や退場の途中の画面には重ねない。完了の知らせか、次の指でやり直す。
		let top = self.top_screen();

		if top.isBeingPresented()
			|| top
				.presentedViewController()
				.is_some_and(|child| child.isBeingDismissed())
		{
			return;
		}

		let owner = Weak::from_retained(&self.retain());
		let next = RcBlock::new(move || {
			ruvo_host_apple::callback(|| {
				if let Some(owner) = owner.load() {
					owner.retry_blocked_later();
				}
			});
		});

		if !self.present_refused_sheet(&next)
			&& let Some(screen) = self.refused_dialog()
		{
			self.present_screen(&screen, true, Some(&next));
		}
	}
}
