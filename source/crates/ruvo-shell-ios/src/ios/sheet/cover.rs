//! 任意の TSX を載せる全画面、中央の確認画面、左右の引き出し。
//! UIKit の画面へ描画面を移し、中央と左右ではパネルの範囲だけを見せる。

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::Bool;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{
	NSObjectUIAccessibility, UIAccessibilityIsReduceMotionEnabled, UIColor, UIControl,
	UIControlEvents, UIModalPresentationStyle, UIModalTransitionStyle, UIView,
	UIViewAnimationOptions, UIViewAutoresizing,
};
use ruvo_platform::Rect;
use ruvo_shell_ios::presentation::Kind;

use super::SheetScreen;
use crate::ios::controller::RootController;
use crate::ios::dialog::is_menu;
use crate::ios::present::holds_menu;
use crate::ios::transition::moved;

/// 背景を暗くする強さ。
const DIM: f64 = 0.36;

/// TSX のパネルを切り抜く面と、外側へのタップを受け取る面。
#[derive(Clone)]
pub(super) struct Cover {
	panel: Retained<UIView>,
	backdrop: Retained<UIControl>,
	side: Option<f64>,
}

impl Cover {
	/// 全画面と下から出すシートでは、画面のビューをそのまま使う。
	pub(super) fn new(mtm: MainThreadMarker, kind: Kind) -> Option<Self> {
		let side = match kind {
			Kind::Left => Some(-1.0),
			Kind::Right => Some(1.0),
			Kind::Dialog => None,
			_ => return None,
		};

		Some(Self {
			panel: UIView::new(mtm),
			backdrop: UIControl::new(mtm),
			side,
		})
	}

	/// 背景は UIKit が受け取る。パネルの内側では、これまでどおり描画面と OS の部品が操作を受ける。
	fn install(&self, screen: &SheetScreen) {
		let root = screen.content();

		root.setBackgroundColor(Some(&UIColor::clearColor()));
		root.setAccessibilityViewIsModal(true, screen.mtm());
		self.backdrop.setFrame(root.bounds());
		self.backdrop.setAutoresizingMask(
			UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
		);
		self.backdrop
			.setBackgroundColor(Some(&UIColor::blackColor()));
		self.backdrop.setAlpha(DIM);
		// SAFETY: 同じメインスレッドで所有する SheetScreen に引数なしのメソッドを定義した。
		// UIControl は相手を保持しない。背景はこの画面が開いている間だけ操作できる。
		unsafe {
			self.backdrop.addTarget_action_forControlEvents(
				Some(screen),
				sel!(ruvoBackdrop),
				UIControlEvents::TouchUpInside,
			);
		}
		self.panel.setClipsToBounds(true);
		self.panel
			.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));

		if self.side.is_none() {
			// default.css の .ruvo-dialog-panel と同じ角丸にそろえる。
			self.panel.layer().setCornerRadius(12.0);
		}

		root.addSubview(&self.backdrop);
		root.addSubview(&self.panel);
	}

	/// 枠内の座標を画面と同じにする。読み上げ要素やキー入力の位置も二重にずれない。
	fn place(&self, frame: Rect) {
		let x = f64::from(frame.x);
		let y = f64::from(frame.y);
		let width = f64::from(frame.width);
		let height = f64::from(frame.height);

		let bounds = CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));
		let center = CGPoint::new(x + width * 0.5, y + height * 0.5);

		if self.panel.bounds() != bounds {
			self.panel.setBounds(bounds);
		}

		if self.panel.center() != center {
			self.panel.setCenter(center);
		}
	}

	/// パネルだけを左右の画面外へ動かす。背景はその場で濃さを変える。
	fn position(&self, shown: bool) {
		let width = self.panel.bounds().size.width;
		let offset = if shown {
			0.0
		} else {
			width * self.side.unwrap_or_default()
		};

		self.panel.setTransform(moved(offset, 0.0));
		self.backdrop.setAlpha(if shown { DIM } else { 0.0 });
	}

	/// 表示中に閉じられたときも、途中の位置から動かす。
	fn slide(&self, shown: bool, done: Option<&DynBlock<dyn Fn(Bool)>>) {
		let cover = self.clone();
		let animate = RcBlock::new(move || {
			ruvo_host_apple::callback(|| cover.position(shown));
		});

		UIView::animateWithDuration_delay_options_animations_completion(
			0.25,
			0.0,
			UIViewAnimationOptions::BeginFromCurrentState | UIViewAnimationOptions::CurveEaseInOut,
			&animate,
			done,
			self.panel.mtm(),
		);
	}
}

impl SheetScreen {
	/// 表示の種類に合わせて UIKit の画面を用意する。
	pub(super) fn prepare(&self) {
		match self.ivars().kind {
			Kind::Sheet => {}
			Kind::Modal => self.setModalPresentationStyle(UIModalPresentationStyle::FullScreen),
			_ => {
				self.setModalPresentationStyle(UIModalPresentationStyle::OverFullScreen);
				self.setModalTransitionStyle(UIModalTransitionStyle::CrossDissolve);
			}
		}

		if let Some(cover) = &self.ivars().cover {
			cover.install(self);
		} else {
			self.content()
				.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
		}
	}

	/// 描画面を載せるビュー。確認画面と引き出しだけ切り抜く。
	pub(super) fn parent_of_canvas(&self) -> Retained<UIView> {
		self.ivars()
			.cover
			.as_ref()
			.map_or_else(|| self.content(), |cover| cover.panel.clone())
	}

	/// 描画面の枠を決める。高さを OS が変える下のシートだけ、上端を合わせて動かす。
	pub(super) fn canvas_frame(&self, size: CGSize, frame: Rect) -> CGRect {
		if let Some(cover) = &self.ivars().cover {
			cover.place(frame);
		}

		let origin = if self.ivars().kind == Kind::Sheet {
			let x = (self.content().bounds().size.width - size.width) / 2.0;

			CGPoint::new(x, -f64::from(frame.y))
		} else {
			CGPoint::ZERO
		};

		CGRect::new(origin, size)
	}

	/// 左右から表示するときだけ、UIKit のビューの位置を動かす。
	fn drawer(&self) -> Option<&Cover> {
		self.ivars()
			.cover
			.as_ref()
			.filter(|cover| cover.side.is_some())
	}

	/// シートや全画面は UIKit の標準の動きで出す。
	pub(super) fn show_on(&self, owner: &RootController, retried: Option<&DynBlock<dyn Fn()>>) {
		if let Some(cover) = self
			.drawer()
			.filter(|_| !UIAccessibilityIsReduceMotionEnabled())
		{
			cover.position(false);
			// 出せていない間に動かすと、出し直したときに動きが見えない。
			if owner.present_screen(self, false, retried) {
				cover.slide(true, None);
			} else {
				cover.position(true);
			}
		} else {
			owner.present_screen(self, true, retried);
		}
	}

	/// この画面を、上に残るメニューごと閉じる。
	pub(super) fn dismiss_whole(&self, animated: bool, done: Option<&DynBlock<dyn Fn()>>) {
		// 閉じる途中のメニューを持つ画面で自身を閉じると、メニューだけが閉じる。親から閉じる。
		let parent = self
			.presentedViewController()
			.filter(|child| is_menu(child))
			.and_then(|_| self.presentingViewController());

		let menu = holds_menu(self)
			|| (self.presentingViewController()).is_some_and(|view| holds_menu(&view));

		match parent {
			Some(parent) => parent.dismissViewControllerAnimated_completion(animated, done),
			None => self.dismissViewControllerAnimated_completion(animated, done),
		}

		// メニューと重なって退場が始まらなければ覚え、メニューが外れた知らせで一度だけ頼み直す。
		if menu
			&& self.presentingViewController().is_some()
			&& !self.isBeingDismissed()
			&& let Some(owner) = self.ivars().owner.load()
		{
			owner.set_dismiss_refused(self);
		}
	}

	/// 引き出しは最後まで中身を残してから画面を外す。画面は弱く持ち、循環させない。
	pub(super) fn leave(&self, done: RcBlock<dyn Fn()>) {
		if let Some(cover) = self
			.drawer()
			.filter(|_| !UIAccessibilityIsReduceMotionEnabled())
		{
			let screen = Weak::from_retained(&self.retain());
			let finish = RcBlock::new(move |_: Bool| {
				ruvo_host_apple::callback(|| {
					if let Some(screen) = screen.load() {
						screen.dismiss_whole(false, Some(&done));
					}
				});
			});

			cover.slide(false, Some(&finish));
		} else {
			self.dismiss_whole(true, Some(&done));
		}
	}
}
