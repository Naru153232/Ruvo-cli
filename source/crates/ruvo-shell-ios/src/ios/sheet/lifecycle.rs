//! SDK の表示指示と UIKit の完了通知に合わせて、描画面と開く前の写しを移す。

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_ui_kit::{NSObjectUIAccessibility, UIView, UIViewAutoresizing, UIViewController};
use ruvo_platform::{Control, NodeId, Overlay, OverlayContent, Rect};
use ruvo_shell_ios::presentation::{Kind, foremost, heights, opening};

use super::super::present::holds_menu;
use super::super::timing;
use super::{Cover, Phase, RootController, ScreenIvars, Sheet, SheetScreen, configure};

/// 描画面に載った子の管理者も一緒に移す。ビューだけを移すと UIKit が表示時に親の不一致で停止する。
/// 部品の内部のビュー階層と制約、子の選択状態は保ち、描画面の外にいる子には触れない。
fn move_canvas(
	canvas: &UIView,
	from: &UIViewController,
	to: &UIViewController,
	insert: impl FnOnce(),
) {
	let children: Vec<_> = from
		.childViewControllers()
		.iter()
		.filter(|child| {
			child
				.viewIfLoaded()
				.is_some_and(|view| view.isDescendantOfView(canvas))
		})
		.collect();

	for child in &children {
		child.willMoveToParentViewController(None);
	}
	// ウィンドウを離れる通知は元の親の下で受け、再び入るときには新しい親を設定済みにする。
	if !children.is_empty() {
		canvas.removeFromSuperview();
	}
	for child in &children {
		child.removeFromParentViewController();
		to.addChildViewController(child);
	}
	insert();
	for child in &children {
		child.didMoveToParentViewController(Some(to));
	}
}

/// 表示中の管理者に対して行う一段分の操作。
enum Step {
	Present,
	Update(usize, Phase, bool),
	Remove(Phase),
}

/// 奥の親が閉じたら、その退場用に残っている子を独立した画面として開き直さない。
fn destination(stack: &[Sheet], panels: &[Overlay]) -> Option<usize> {
	let top = foremost(panels)?;
	for sheet in stack {
		if let Some(index) = panels.iter().position(|p| {
			p.node == sheet.node
				&& matches!(&p.content, OverlayContent::Control(c) if c.text == "closing")
		}) && index < top
			&& (sheet.phase != Phase::Open || stack.iter().any(|s| s.node == panels[top].node))
		{
			return Some(index);
		}
	}
	Some(top)
}

/// 同じ親が開いたままで、より手前に標準シートが追加されたときだけ一段重ねる。
fn next_step(stack: &[Sheet], panels: &[Overlay], selected: Option<usize>) -> Step {
	let Some((current, parents)) = stack.split_last() else {
		return Step::Present;
	};
	let Some(index) = selected else {
		return Step::Remove(current.phase);
	};
	let open_sheet = |panel: &Overlay| {
		matches!(&panel.content, OverlayContent::Control(c)
		if c.variant.is_empty() && c.text != "closing")
	};
	if parents.iter().any(|parent| {
		!panels
			.iter()
			.any(|p| p.node == parent.node && open_sheet(p))
	}) {
		return Step::Remove(current.phase);
	}
	let Some(active) = panels.iter().position(|panel| {
		panel.node == current.node
			&& matches!(&panel.content, OverlayContent::Control(c) if c.variant == current.control.variant)
	}) else {
		return Step::Remove(current.phase);
	};
	let OverlayContent::Control(control) = &panels[active].content else {
		return Step::Remove(current.phase);
	};
	let closing_to_parent = control.text == "closing"
		&& parents
			.last()
			.is_some_and(|parent| parent.node == panels[index].node);
	if active == index || closing_to_parent {
		let reopen = control.text != "closing" && current.control.text != control.text;
		return Step::Update(active, current.phase, reopen);
	}
	if current.phase == Phase::Open
		&& active < index
		&& open_sheet(&panels[active])
		&& open_sheet(&panels[index])
	{
		return Step::Present;
	}
	Step::Remove(current.phase)
}

impl RootController {
	/// 既存の面を更新するたびには写しを作らず、新しい面を重ねるときだけ取る。
	pub(in crate::ios) fn sheet_snapshot(&self, panels: &[Overlay]) -> Option<Retained<UIView>> {
		let index = foremost(panels)?;
		let panel = &panels[index];
		let OverlayContent::Control(control) = &panel.content else {
			return None;
		};
		{
			let stack = self.ivars().sheets.borrow();
			if stack.iter().any(|sheet| sheet.node == panel.node)
				|| !matches!(next_step(&stack, panels, Some(index)), Step::Present)
			{
				return None;
			}
		}
		opening(control, panel.frame)?;
		self.text_view().snapshotViewAfterScreenUpdates(false)
	}

	/// UIKit への操作は借用を終えてから行う。親の画面は作り直さず、手前から順に戻す。
	pub(in crate::ios) fn sync_sheet(
		&self,
		mut panels: Vec<Overlay>,
		snapshot: Option<Retained<UIView>>,
	) {
		let selected = destination(&self.ivars().sheets.borrow(), &panels);
		loop {
			let step = next_step(&self.ivars().sheets.borrow(), &panels, selected);
			match step {
				Step::Present => {
					if let Some(index) = selected {
						let panel = panels.swap_remove(index);
						if let OverlayContent::Control(control) = panel.content {
							self.open_sheet(panel.node, control, panel.frame, snapshot);
						}
					}
					return;
				}
				Step::Update(index, phase, reopen) => {
					let panel = panels.swap_remove(index);
					if let OverlayContent::Control(control) = panel.content {
						self.sync_current(phase, reopen, control, panel.frame);
					}
					return;
				}
				Step::Remove(phase) => {
					if phase != Phase::Closed {
						self.dismiss_sheet(false);
					}
					self.end_sheet();
				}
			}
		}
	}

	/// 最前面の一段下の管理者。最初のシートのときだけルートになる。
	fn presenting_parent(&self) -> Retained<UIViewController> {
		let sheets = self.ivars().sheets.borrow();
		sheets.iter().rev().nth(1).map_or_else(
			|| self.retain().into_super(),
			|parent| parent.screen.clone().into_super(),
		)
	}

	/// 退場中は最新の指示だけを残す。再表示してすぐ閉じた場合にも古い指示で開かない。
	fn sync_current(&self, phase: Phase, reopen: bool, control: Control, frame: Rect) {
		match phase {
			Phase::Open if control.text == "closing" => self.dismiss_sheet(true),
			Phase::Open => self.update_sheet(control, frame),
			Phase::Closed if !reopen => {}
			Phase::Leaving | Phase::Closed => {
				if let Some(sheet) = self.ivars().sheets.borrow_mut().last_mut() {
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
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot.last_mut() else {
				return;
			};

			opening(&sheet.control, sheet.frame).map(|(kind, index)| {
				sheet.phase = Phase::Open;
				sheet.index = index;
				sheet.stuck = false;
				sheet.operations.clear();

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

	/// 退場した本人の、今の回の完了だけを受け取る。別の面を出した後の通知は無視する。
	fn sheet_closed(&self, sender: &SheetScreen, round: u32) -> bool {
		{
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot.last_mut().filter(|sheet| {
				sheet.phase == Phase::Leaving
					&& sheet.round == round
					&& std::ptr::eq(&*sheet.screen, sender)
			}) else {
				return false;
			};

			sheet.phase = Phase::Closed;
			sheet.stuck = false;
			sheet.operations.clear();
		}

		self.reopen_sheet();
		true
	}

	/// 画面の写しを残して描画面をシートへ移し、シートを出す。
	fn open_sheet(
		&self,
		node: NodeId,
		control: Control,
		frame: Rect,
		snapshot: Option<Retained<UIView>>,
	) {
		let Some((kind, index)) = opening(&control, frame) else {
			return;
		};

		let canvas = self.text_view();
		let Some(container) = canvas.superview() else {
			return;
		};
		let Some(snapshot) = snapshot.or_else(|| canvas.snapshotViewAfterScreenUpdates(false))
		else {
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
		// 子が閉じてから親の描画が戻るまで、背面に操作を通さない。
		snapshot.setUserInteractionEnabled(true);
		snapshot.setAccessibilityElementsHidden(true, self.mtm());
		container.addSubview(&snapshot);

		if kind == Kind::Sheet {
			configure(&screen, &control, index);
		}

		self.ivars().sheets.borrow_mut().push(Sheet {
			node,
			screen: screen.clone(),
			snapshot,
			insets,
			control,
			frame,
			index,
			phase: Phase::Open,
			refused: false,
			stuck: false,
			round: 0,
			operations: Vec::new(),
		});
		self.show_sheet(&screen);
	}

	/// 描画面と読み上げを一緒に移す。
	fn show_sheet(&self, screen: &SheetScreen) {
		let canvas = self.text_view();

		canvas.setAutoresizingMask(UIViewAutoresizing::None);
		let parent = screen.parent_of_canvas();
		screen
			.content()
			.setAccessibilityViewIsModal(true, self.mtm());
		let presenter = self.presenting_parent();
		if let Some(back) = presenter.viewIfLoaded() {
			back.setAccessibilityElementsHidden(true, self.mtm());
		}
		move_canvas(canvas, &presenter, screen, || parent.addSubview(canvas));
		self.place_sheet();
		canvas.reset_accessibility_container();

		timing::mark("sheet present");

		screen.show_on(self, None);
	}

	/// 出し直しを待つシートがあるか。
	pub(in crate::ios) fn has_refused_sheet(&self) -> bool {
		self.refused_sheet().is_some()
	}

	/// 出し直しを待つシートのうち下の一つを出す。待つものがなければ `false`。
	pub(in crate::ios) fn present_refused_sheet(&self, next: &DynBlock<dyn Fn()>) -> bool {
		let Some(screen) = self.refused_sheet() else {
			return false;
		};

		screen.show_on(self, Some(next));
		self.place_sheet();
		true
	}

	/// 出し直しを待つシートのうち、いちばん下の画面。
	fn refused_sheet(&self) -> Option<Retained<SheetScreen>> {
		(self.ivars().sheets.borrow().iter())
			.find(|sheet| {
				sheet.refused
					&& sheet.phase == Phase::Open
					&& sheet.screen.presentingViewController().is_none()
			})
			.map(|sheet| sheet.screen.clone())
	}

	/// この画面のシートに、出し直しを待つかを記録する。
	pub(in crate::ios) fn set_sheet_refused(&self, screen: &UIViewController, refused: bool) {
		for sheet in self.ivars().sheets.borrow_mut().iter_mut() {
			let own: &UIViewController = &sheet.screen;

			if std::ptr::eq(own, screen) {
				sheet.refused = refused;
			}
		}
	}

	/// 退場中のシートで、UIKit が退場を始めなかったことを覚える。
	pub(super) fn set_dismiss_refused(&self, sender: &SheetScreen) {
		if let Some(sheet) = self.ivars().sheets.borrow_mut().last_mut()
			&& sheet.phase == Phase::Leaving
			&& std::ptr::eq(&*sheet.screen, sender)
		{
			sheet.stuck = true;
			timing::mark_all(&sheet.operations, "dismiss not started (menu)");
		}
	}

	/// 退場のやり直しを待つシートがあるか。
	pub(in crate::ios) fn has_stuck_sheet(&self) -> bool {
		(self.ivars().sheets.borrow().last())
			.is_some_and(|sheet| sheet.stuck && sheet.phase == Phase::Leaving)
	}

	/// メニューが外れた後に、同じシートの退場だけをもう一度頼む。
	///
	/// 上に何かを出している間に閉じると、その表示だけが閉じるので待つ。頼み直したら `true`。
	pub(in crate::ios) fn retry_stuck_sheet(&self) -> bool {
		let screen = {
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot
				.last_mut()
				.filter(|sheet| sheet.stuck && sheet.phase == Phase::Leaving)
			else {
				return false;
			};

			if sheet.screen.presentedViewController().is_some()
				|| (sheet.screen.presentingViewController())
					.is_some_and(|parent| holds_menu(&parent))
			{
				return false;
			}

			sheet.stuck = false;

			// 既に外れたか、閉じている途中なら、何も頼まない。
			if sheet.screen.presentingViewController().is_none() || sheet.screen.isBeingDismissed()
			{
				return false;
			}

			sheet.screen.clone()
		};

		self.leave_sheet(&screen, true);
		true
	}

	/// 退場を待っているのに、UIKit からは外れ終えている最前面のシートと、その退場の回。
	fn lost_leave(&self) -> Option<(Retained<SheetScreen>, u32)> {
		(self.ivars().sheets.borrow().last())
			.filter(|sheet| {
				sheet.phase == Phase::Leaving
					&& sheet.screen.presentingViewController().is_none()
					&& !sheet.screen.isBeingDismissed()
					&& !sheet.screen.isBeingPresented()
			})
			.map(|sheet| (sheet.screen.clone(), sheet.round))
	}

	/// 完了の知らせが届かないまま外れた退場があるか。
	pub(in crate::ios) fn has_lost_leave(&self) -> bool {
		self.lost_leave().is_some()
	}

	/// 外れ終えた退場を完了にする。画面は閉じない。後から完了が届いても、回と状態の照合で無視する。
	pub(in crate::ios) fn finish_lost_leave(&self) {
		if let Some((screen, round)) = self.lost_leave() {
			if let Some(sheet) = self.ivars().sheets.borrow().last() {
				timing::mark_all(
					&sheet.operations,
					"dismiss completion missing, already removed",
				);
			}

			self.sheet_closed(&screen, round);
		}
	}

	/// 最前面のシートが退場の完了を待っているか。
	pub(in crate::ios) fn has_leaving_sheet(&self) -> bool {
		(self.ivars().sheets.borrow().last()).is_some_and(|sheet| sheet.phase == Phase::Leaving)
	}

	/// 届いた指定に合わせて、開いているシートを直す。
	fn update_sheet(&self, control: Control, frame: Rect) {
		let changed = {
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot.last_mut() else {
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
		let Some((screen, frame)) = (self.ivars().sheets.try_borrow().ok()).and_then(|slot| {
			(slot.last().filter(|sheet| sheet.phase == Phase::Open))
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
		let Some((snapshot, screen)) = (self.ivars().sheets.borrow().last())
			.map(|sheet| (sheet.snapshot.clone(), sheet.screen.clone()))
		else {
			return;
		};
		let canvas = self.text_view();
		let Some(container) = snapshot.superview() else {
			return;
		};

		// UIKit の終了通知と SDK が面を外す処理の両方から呼ばれることがある。
		if canvas.superview().as_deref() == Some(&*container) {
			return;
		}

		let parent = self.presenting_parent();
		if self.ivars().sheets.borrow().len() > 1 {
			// 親の座標は全画面のまま保つ。シートの見えている高さに縮めない。
			canvas.setFrame(snapshot.frame());
			canvas.setAutoresizingMask(UIViewAutoresizing::None);
		} else {
			canvas.setFrame(container.bounds());
			canvas.setAutoresizingMask(
				UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
			);
		}
		move_canvas(canvas, &screen, &parent, || {
			container.insertSubview_belowSubview(canvas, &snapshot);
		});
		canvas.reset_accessibility_container();
	}

	/// アプリの指定でシートを閉じる。閉じる動きの後に描画面を戻す。
	fn dismiss_sheet(&self, animated: bool) {
		let screen = {
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot.last_mut() else {
				return;
			};

			sheet.phase = if animated {
				Phase::Leaving
			} else {
				Phase::Closed
			};
			sheet.control.text = "closing".to_owned();
			sheet.round = sheet.round.wrapping_add(1);
			// この時点の操作を覚える。やり直しは別の実行ループなので、後からは分からない。
			sheet.operations = timing::operations();
			sheet.screen.clone()
		};

		// UIKit に断られて出ていないシートは、退場を頼まずに描画面を戻す。
		let refused = (self.ivars().sheets.borrow().last()).is_some_and(|sheet| sheet.refused);

		if refused && screen.presentingViewController().is_none() {
			if let Some(sheet) = self.ivars().sheets.borrow_mut().last_mut() {
				sheet.phase = Phase::Closed;
				sheet.refused = false;
			}
			self.restore_canvas();
			return;
		}

		if !animated {
			screen.dismiss_whole(false, None);
			return;
		}

		self.leave_sheet(&screen, false);
	}

	/// 閉じる動きを頼み、完了でシートの状態を進める。`retry` はメニューの後の頼み直し。
	fn leave_sheet(&self, screen: &SheetScreen, retry: bool) {
		let owner = Weak::from_retained(&self.retain());
		let sender = Weak::from_retained(&screen.retain());
		let Some((round, operations)) = (self.ivars().sheets.borrow().last())
			.map(|sheet| (sheet.round, sheet.operations.clone()))
		else {
			return;
		};
		let (request, completion) = if retry {
			(
				"screen.leave retry",
				"sheet UIKit dismiss completed (retry)",
			)
		} else {
			("screen.leave", "sheet UIKit dismiss completed (initial)")
		};

		timing::mark_all(&operations, request);

		if holds_menu(screen) {
			timing::mark_all(&operations, "menu still presented");
		}

		let done = RcBlock::new(move || {
			ruvo_host_apple::callback(|| {
				let Some((owner, sender)) = owner.load().zip(sender.load()) else {
					return;
				};

				timing::mark_all(&operations, completion);

				if !owner.sheet_closed(&sender, round) {
					timing::mark_all(&operations, "dismiss completion ignored (stale)");
				}

				// 退場を待っていた表示があれば出す。
				owner.retry_blocked_later();
			});
		});

		screen.leave(done);
	}

	/// 写しを外して、シートの状態を捨てる。描画面がシートに残っていれば先に戻す。
	fn end_sheet(&self) {
		self.restore_canvas();

		let finished = self.ivars().sheets.borrow_mut().pop();
		if let Some(sheet) = finished {
			if let Some(back) = sheet.snapshot.superview() {
				back.setAccessibilityElementsHidden(false, self.mtm());
			}
			sheet.snapshot.removeFromSuperview();
		}

		// 子を開いたときに OS が親を広げても、親で最後に選んだ高さに戻す。
		let parent = self
			.ivars()
			.sheets
			.borrow()
			.last()
			.map(|sheet| (sheet.screen.clone(), sheet.control.clone(), sheet.index));
		if let Some((screen, control, index)) = parent {
			configure(&screen, &control, index);
			self.place_sheet();
		} else {
			self.update_viewport();
		}

		// SDK の片付けで退場の完了を待たずに捨てた場合も、待っている表示を見直す。
		self.retry_blocked_later();
	}
}
