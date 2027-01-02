//! SDK の表示指示と UIKit の完了通知に合わせて、描画面と開く前の写しを移す。

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_ui_kit::UIViewAutoresizing;
use ruvo_platform::{Control, NodeId, Overlay, OverlayContent, Rect};
use ruvo_shell_ios::presentation::{Kind, heights, opening};

use super::{Cover, Phase, RootController, ScreenIvars, Sheet, SheetScreen, configure};

impl RootController {
	/// 新しい一覧の印に合わせて、シートを開く、直す、閉じる。
	pub(in crate::ios) fn sync_sheet(&self, found: Option<Overlay>) {
		let found = found.and_then(|overlay| match overlay.content {
			OverlayContent::Control(control) => Some((overlay.node, control, overlay.frame)),
			_ => None,
		});
		let current = self.ivars().sheet.borrow().as_ref().map(|sheet| {
			let replace = found.as_ref().is_some_and(|(node, control, _)| {
				sheet.node != *node || sheet.control.variant != control.variant
			});
			let reopen = found.as_ref().is_some_and(|(_, control, _)| {
				control.text != "closing" && control.text != sheet.control.text
			});

			(sheet.phase, replace, reopen)
		});

		if let Some((phase, replace, reopen)) = current {
			if !replace && let Some((_, control, frame)) = found {
				self.sync_current(phase, reopen, control, frame);
				return;
			}

			// 印の削除、別の要素への変更、表示の種類の変更は、描画面を一度戻す。
			if phase != Phase::Closed {
				self.dismiss_sheet(false);
			}

			self.end_sheet();
		}

		if let Some((node, control, frame)) = found {
			self.open_sheet(node, control, frame);
		}
	}

	/// 退場中は最新の指示だけを残す。再表示してすぐ閉じた場合にも古い指示で開かない。
	fn sync_current(&self, phase: Phase, reopen: bool, control: Control, frame: Rect) {
		match phase {
			Phase::Open if control.text == "closing" => self.dismiss_sheet(true),
			Phase::Open => self.update_sheet(control, frame),
			Phase::Closed if !reopen => {}
			Phase::Leaving | Phase::Closed => {
				if let Some(sheet) = self.ivars().sheet.borrow_mut().as_mut() {
					sheet.control = control;
					sheet.frame = frame;
				}

				if phase == Phase::Closed {
					self.reopen_sheet();
				}
			}
		}
	}

	/// 開き直すときは元の写しを残す。退場中の面を背景に写し込まない。
	fn reopen_sheet(&self) {
		let ready = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};

			opening(&sheet.control, sheet.frame).map(|(kind, index)| {
				sheet.phase = Phase::Open;
				sheet.index = index;

				let settings = (kind == Kind::Sheet).then(|| sheet.control.clone());

				(sheet.screen.clone(), settings, index)
			})
		};

		if let Some((screen, settings, index)) = ready {
			if let Some(control) = settings {
				configure(&screen, &control, index);
			}

			self.show_sheet(&screen);
		} else {
			self.restore_canvas();
		}
	}

	/// 退場した本人からの完了だけを受け取る。別の面を出した後の通知は無視する。
	fn sheet_closed(&self, sender: &SheetScreen) {
		{
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut().filter(|sheet| {
				sheet.phase == Phase::Leaving && std::ptr::eq(&*sheet.screen, sender)
			}) else {
				return;
			};

			sheet.phase = Phase::Closed;
		}

		self.reopen_sheet();
	}

	/// 画面の写しを残して描画面をシートへ移し、シートを出す。
	fn open_sheet(&self, node: NodeId, control: Control, frame: Rect) {
		let Some((kind, index)) = opening(&control, frame) else {
			return;
		};

		let canvas = self.text_view();
		let Some(container) = canvas.superview() else {
			return;
		};
		let Some(snapshot) = canvas.snapshotViewAfterScreenUpdates(false) else {
			return;
		};
		let screen = SheetScreen::alloc(self.mtm()).set_ivars(ScreenIvars {
			owner: Weak::from_retained(&self.retain()),
			kind,
			cover: Cover::new(self.mtm(), kind),
		});
		// SAFETY: UIViewController の init を呼ぶ。
		let screen: Retained<SheetScreen> = unsafe { msg_send![super(screen), init] };
		let insets = canvas.safeAreaInsets();

		screen.prepare();
		snapshot.setFrame(canvas.frame());
		snapshot.setUserInteractionEnabled(false);
		container.addSubview(&snapshot);

		if kind == Kind::Sheet {
			configure(&screen, &control, index);
		}

		*self.ivars().sheet.borrow_mut() = Some(Sheet {
			node,
			screen: screen.clone(),
			snapshot,
			insets,
			control,
			frame,
			index,
			phase: Phase::Open,
		});
		self.show_sheet(&screen);
	}

	/// 描画面と読み上げを一緒に移す。
	fn show_sheet(&self, screen: &SheetScreen) {
		let canvas = self.text_view();

		canvas.setAutoresizingMask(UIViewAutoresizing::None);
		screen.parent_of_canvas().addSubview(canvas);
		self.place_sheet();
		canvas.refresh_accessibility();
		screen.show_on(&self.top_screen());
	}

	/// 届いた指定に合わせて、開いているシートを直す。
	fn update_sheet(&self, control: Control, frame: Rect) {
		let changed = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};
			let old = &sheet.control;
			let changed = (&old.items, &old.min, old.at_max, old.value)
				!= (&control.items, &control.min, control.at_max, control.value);

			if old.value != control.value {
				sheet.index = control.value.unwrap_or(0.0).max(0.0) as usize;
			}

			let settings = (changed && sheet.screen.ivars().kind == Kind::Sheet)
				.then(|| (sheet.screen.clone(), sheet.index, control.clone()));

			sheet.control = control;
			sheet.frame = frame;
			settings
		};

		if let Some((screen, index, control)) = changed
			&& !heights(&control).is_empty()
		{
			configure(&screen, &control, index);
		}

		self.place_sheet();
	}

	/// 面の左上がシートの左上に来るように、描画面を置く。
	pub(in crate::ios) fn place_sheet(&self) {
		let Some((screen, frame)) = (self.ivars().sheet.try_borrow().ok()).and_then(|slot| {
			(slot.as_ref().filter(|sheet| sheet.phase == Phase::Open))
				.map(|sheet| (sheet.screen.clone(), sheet.frame))
		}) else {
			return;
		};
		let canvas = self.text_view();
		let content = screen.parent_of_canvas();

		if (canvas.superview()).is_none_or(|parent| !std::ptr::eq(&*parent, &*content)) {
			return;
		}

		// 回転の後は、ウィンドウの大きさに合わせ直す。
		let size = (content.window()).map_or(canvas.bounds().size, |window| window.bounds().size);

		let frame = screen.canvas_frame(size, frame);

		if canvas.frame() != frame {
			canvas.setFrame(frame);
		}

		self.update_viewport();
	}

	/// 描画面を元の場所へ戻す。写しは、SDK が面を片付けるまで手前に残す。
	pub(super) fn restore_canvas(&self) {
		let Some(snapshot) =
			(self.ivars().sheet.borrow().as_ref()).map(|sheet| sheet.snapshot.clone())
		else {
			return;
		};
		let canvas = self.text_view();
		let Some(container) = snapshot.superview() else {
			return;
		};

		canvas.setFrame(container.bounds());
		canvas.setAutoresizingMask(
			UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
		);
		container.insertSubview_belowSubview(canvas, &snapshot);
		canvas.refresh_accessibility();
		self.becomeFirstResponder();
	}

	/// アプリの指定でシートを閉じる。閉じる動きの後に描画面を戻す。
	fn dismiss_sheet(&self, animated: bool) {
		let screen = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};

			sheet.phase = if animated {
				Phase::Leaving
			} else {
				Phase::Closed
			};
			sheet.control.text = "closing".to_owned();
			sheet.screen.clone()
		};

		if !animated {
			screen.dismissViewControllerAnimated_completion(false, None);
			return;
		}

		let owner = Weak::from_retained(&self.retain());
		let sender = Weak::from_retained(&screen);
		let done = RcBlock::new(move || {
			ruvo_host_apple::callback(|| {
				if let Some((owner, sender)) = owner.load().zip(sender.load()) {
					owner.sheet_closed(&sender);
				}
			});
		});

		screen.leave(done);
	}

	/// 写しを外して、シートの状態を捨てる。描画面がシートに残っていれば先に戻す。
	fn end_sheet(&self) {
		self.restore_canvas();

		if let Some(sheet) = self.ivars().sheet.take() {
			sheet.snapshot.removeFromSuperview();
		}

		self.update_viewport();
	}
}
