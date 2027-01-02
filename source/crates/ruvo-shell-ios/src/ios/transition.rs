//! 画面の移り変わりを、UIKit のアニメーションで見せる。
//!
//! 切り替える前の画面の写しと、切り替えた後の描画面を動かす。時間と動き方は、
//! UIKit の画面の移り変わりと同じ、OS の既定のばねを使う。

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message};
use objc2_core_foundation::{CGAffineTransform, CGSize};
use objc2_ui_kit::{
	UIColor, UISpringTimingParameters, UIUserInterfaceLayoutDirection, UIView, UIViewAnimating,
	UIViewAnimatingPosition, UIViewPropertyAnimator,
};

use super::controller::RootController;

/// 下に残る画面がずれる幅の、画面の幅に対する割合。
const PARALLAX: f64 = 0.3;
/// 下に残る画面を暗くする濃さ。
const DIM: f64 = 0.1;

/// 移り変わりの種類。
#[derive(Clone, Copy)]
enum Kind {
	/// 新しい画面が横から重なる。
	Push,
	/// 手前の画面が横へ出る。
	Pop,
	/// 新しい画面が下から重なる。
	Present,
	/// 手前の画面が下へ出る。
	Dismiss,
}

/// 進めている移り変わり。
pub struct Transition {
	kind: Kind,
	/// 切り替える前の画面の写し。
	old: Retained<UIView>,
	/// 下になる画面を暗くする面。
	dim: Option<Retained<UIView>>,
	animator: Option<Retained<UIViewPropertyAnimator>>,
}

impl Transition {
	/// 動きを止めて、写しを外す。
	fn finish(self) {
		if let Some(animator) = &self.animator {
			animator.stopAnimation(true);
		}

		self.remove_views();
	}

	/// 完了済みのアニメーターには停止を求めず、表示に使ったものだけ外す。
	fn remove_views(&self) {
		self.old.removeFromSuperview();

		if let Some(dim) = &self.dim {
			dim.removeFromSuperview();
		}
	}
}

/// 平行移動だけの変形を作る。
pub(super) fn moved(x: f64, y: f64) -> CGAffineTransform {
	CGAffineTransform {
		a: 1.0,
		b: 0.0,
		c: 0.0,
		d: 1.0,
		tx: x,
		ty: y,
	}
}

impl RootController {
	/// 新しい画素を描画面に渡す前に、いま見えている画面の写しを取る。
	pub(super) fn prepare_transition(&self, kind: &str) {
		let kind = match kind.split(':').next() {
			Some("push") => Kind::Push,
			Some("pop") => Kind::Pop,
			Some("present") => Kind::Present,
			Some("dismiss") => Kind::Dismiss,
			_ => return,
		};

		self.end_transition();
		let canvas = self.text_view();
		let Some(old) = canvas.snapshotViewAfterScreenUpdates(false) else {
			return;
		};

		old.setFrame(canvas.frame());
		old.setUserInteractionEnabled(false);
		*self.ivars().transition.borrow_mut() = Some(Transition {
			kind,
			old,
			dim: None,
			animator: None,
		});
	}

	/// 進めている移り変わりを終わらせて、描画面を元の位置に戻す。
	fn end_transition(&self) {
		if let Some(transition) = self.ivars().transition.take() {
			transition.finish();
			self.text_view().setTransform(moved(0.0, 0.0));
		}
	}

	/// 描画面と重ねた部品を切り替えた後に、写しと描画面を動かし始める。
	pub(super) fn start_transition(&self) {
		// ビューの出し入れで UIKit が呼び返しても借用が重ならないよう、取り出してから動かす。
		let waiting = self
			.ivars()
			.transition
			.borrow_mut()
			.take_if(|one| one.animator.is_none());
		let Some(mut transition) = waiting else {
			return;
		};
		let canvas = self.text_view();
		let Some(container) = canvas.superview() else {
			// 表示先がないまま完了を待っても、開始前のアニメーターから通知は届かない。
			return;
		};
		let CGSize { width, height } = canvas.bounds().size;
		let rtl = canvas.effectiveUserInterfaceLayoutDirection()
			== UIUserInterfaceLayoutDirection::RightToLeft;
		let side = if rtl { -width } else { width };
		let under = moved(-side * PARALLAX, 0.0);
		let old = transition.old.clone();
		let kind = transition.kind;
		let dim = matches!(kind, Kind::Push | Kind::Pop).then(|| {
			let dim = UIView::new(self.mtm());

			dim.setFrame(canvas.frame());
			dim.setUserInteractionEnabled(false);
			dim.setBackgroundColor(Some(&UIColor::blackColor()));
			dim.setAlpha(if matches!(kind, Kind::Push) { 0.0 } else { DIM });
			dim
		});

		match kind {
			// 写しと暗くする面を下に置き、新しい画面を横か下の外から入れる。
			Kind::Push | Kind::Present => {
				container.insertSubview_belowSubview(&old, canvas);

				if let Some(dim) = &dim {
					container.insertSubview_belowSubview(dim, canvas);
				}

				canvas.setTransform(match kind {
					Kind::Push => moved(side, 0.0),
					_ => moved(0.0, height),
				});
			}
			// 写しを上に置いて外へ出し、下の画面をずれた位置から戻す。
			Kind::Pop => {
				if let Some(dim) = &dim {
					container.insertSubview_aboveSubview(dim, canvas);
				}

				container.addSubview(&old);
				canvas.setTransform(under);
			}
			Kind::Dismiss => container.addSubview(&old),
		}

		let animations = {
			let canvas = canvas.clone();
			let old = old.clone();
			let dim = dim.clone();

			RcBlock::new(move || {
				ruvo_host_apple::callback(|| {
					canvas.setTransform(moved(0.0, 0.0));

					match kind {
						Kind::Push => old.setTransform(under),
						Kind::Pop => old.setTransform(moved(side, 0.0)),
						Kind::Dismiss => old.setTransform(moved(0.0, height)),
						Kind::Present => {}
					}

					if let Some(dim) = &dim {
						// 暗くする面は、下の画面と一緒に動かす。
						dim.setAlpha(if matches!(kind, Kind::Push) { DIM } else { 0.0 });

						if matches!(kind, Kind::Push) {
							dim.setTransform(under);
						}
					}
				});
			})
		};
		let spring = UISpringTimingParameters::new(self.mtm());
		// 既定のばねは自分で長さを決めるので、指定する時間は使われない。
		let animator = UIViewPropertyAnimator::initWithDuration_timingParameters(
			UIViewPropertyAnimator::alloc(self.mtm()),
			0.0,
			objc2::runtime::ProtocolObject::from_ref(&*spring),
		);
		// 完了通知はコントローラーとアニメーターを弱参照し、循環させない。
		let owner = Weak::from_retained(&self.retain());
		let running = Weak::from_retained(&animator);
		let done = RcBlock::new(move |_: UIViewAnimatingPosition| {
			ruvo_host_apple::callback(|| {
				let (Some(owner), Some(running)) = (owner.load(), running.load()) else {
					return;
				};

				if let Some(completed) = ruvo_shell_ios::transition::take_completed(
					&owner.ivars().transition,
					&*running,
					|item| item.animator.as_deref(),
				) {
					completed.remove_views();
				}
			});
		});

		animator.addAnimations(&animations);
		animator.addCompletion(&done);
		transition.dim = dim;
		transition.animator = Some(animator.clone());
		// すぐに完了する場合にも、通知が上の所有者を取り出せるようにする。
		self.ivars().transition.replace(Some(transition));
		animator.startAnimation();
	}
}
