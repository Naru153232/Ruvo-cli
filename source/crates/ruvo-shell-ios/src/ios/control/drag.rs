//! 重ねた UIKit の部品の上から始めた指を、後ろの一覧などを動かす操作に使う。
//!
//! 部品は描画面より手前で指を受けるので、描画面に付けた認識器で動きを見る。部品が使わない向きに動いたら、
//! 部品の操作を取り消して Engine に渡す。判断は Engine の `control_yields` が行う。
//!
//! スクロールで部品が隠れるか外れても指を見失わないよう、認識器は部品ではなく描画面に付ける。

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, sel};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSNumber};
use objc2_ui_kit::{
	UIButton, UIGestureRecognizer, UIGestureRecognizerState as State, UIHoverGestureRecognizer,
	UIPanGestureRecognizer as Pan, UIScreenEdgePanGestureRecognizer, UISwitch, UITouch,
	UITouchType, UIView,
};
use ruvo_platform::{
	Event, Modifiers, Point, PointerButton, PointerEvent, PointerKind, PointerPhase,
};

use super::super::controller::RootController;
use super::TouchGuard;

/// 部品の上の指を見る認識器と、見ている指。
#[derive(Default)]
pub struct ControlDrag {
	pan: OnceCell<Retained<Pan>>,
	/// 触れた部品を切り抜くビュー。
	guard: RefCell<Option<Retained<UIView>>>,
	/// 触れ始めの、描画面での位置。
	start: Cell<CGPoint>,
	/// 触れたスイッチと、触れる前の値。
	held: RefCell<Option<(Retained<UISwitch>, bool)>>,
	/// この指を後ろの操作に取り上げたか。
	taken: Cell<bool>,
}

/// 切り抜きの中のスイッチを返す。
fn switch_in(view: &UIView) -> Option<Retained<UISwitch>> {
	(view.subviews().iter()).find_map(|child| child.downcast_ref::<UISwitch>().map(Message::retain))
}

/// 背後の操作もあり得る部品の切り抜きを返す。暦をめくる指には親の認識器を付けず、
/// 部品を外した後まで大きな暦のビューを保持しない。
fn guard_of(touch: &UITouch, start_x: f32) -> Option<Retained<UIView>> {
	let mut view = touch.view();

	while let Some(current) = view {
		if let Some(guard) = current.downcast_ref::<TouchGuard>() {
			return ruvo_engine::watch_control_drag(*guard.ivars(), start_x).then_some(current);
		}

		view = current.superview();
	}

	None
}

/// 部品の中で進んでいる操作を取り消す。スイッチのつまみなどは、タッチではなく認識器で動く。
fn cancel_inside(view: &UIView) {
	for recognizer in view.gestureRecognizers().iter().flatten() {
		if recognizer.isEnabled() {
			recognizer.setEnabled(false);
			recognizer.setEnabled(true);
		}
	}

	for child in &view.subviews() {
		cancel_inside(&child);
	}
}

/// 位置を Engine の形にする。
fn point(at: CGPoint) -> Point {
	Point {
		x: at.x as f32,
		y: at.y as f32,
	}
}

impl RootController {
	/// 部品の上の指を見る認識器を、描画面に取り付ける。
	pub fn watch_control_drags(&self) {
		// SAFETY: 同じメインスレッドで生存中のコントローラーを非所有のターゲットにする。
		// 認識器はビューが保持し、引数一個のメソッドを同じクラスに定義している。
		let pan = unsafe {
			Pan::initWithTarget_action(
				Pan::alloc(self.mtm()),
				Some(self),
				Some(sel!(ruvoControlDrag:)),
			)
		};

		pan.setMaximumNumberOfTouches(1);
		// マウスとトラックパッドのドラッグは一覧を動かさないので、部品に任せる。
		pan.setAllowedTouchTypes(&NSArray::from_retained_slice(&[
			NSNumber::new_isize(UITouchType::Direct.0),
			NSNumber::new_isize(UITouchType::Pencil.0),
		]));
		pan.setDelegate(Some(ProtocolObject::from_ref(self)));
		self.text_view().addGestureRecognizer(&pan);
		// 画面は一度しか作らないので、前の認識器はない。
		let _ = self.ivars().control_drag.pan.set(pan);
	}

	/// 受け持った指を [`ruvo_shell_ios::pointers::Pointers`] に登録するときの鍵。
	pub(in super::super) fn control_drag_key(&self) -> Option<usize> {
		(self.ivars().control_drag.pan.get()).map(|pan| std::ptr::from_ref::<Pan>(pan).addr())
	}

	/// 部品の上の指を見る認識器か。
	fn is_control_drag(&self, recognizer: &UIGestureRecognizer) -> bool {
		(self.ivars().control_drag.pan.get())
			.is_some_and(|pan| std::ptr::eq::<UIGestureRecognizer>(&***pan, recognizer))
	}

	/// 認識器にこの指を見せるか。部品の上の認識器には、部品に触れた最初の指だけを見せる。
	pub(in super::super) fn receives_touch(
		&self,
		recognizer: &UIGestureRecognizer,
		touch: &UITouch,
	) -> bool {
		if !self.is_control_drag(recognizer) {
			return true;
		}

		if recognizer.numberOfTouches() > 0 {
			return false;
		}

		let drag = &self.ivars().control_drag;
		let start = touch.locationInView(Some(self.text_view()));
		let guard = guard_of(touch, start.x as f32);
		let found = guard.is_some();

		drag.start.set(start);
		drag.taken.set(false);
		drag.held.replace(
			(guard.as_deref())
				.and_then(switch_in)
				.map(|switch| (switch.clone(), switch.isOn())),
		);
		drag.guard.replace(guard);
		found
	}

	/// 動き始めた指を認識してよいか。部品の上の指は、後ろの操作に使うときだけ認識する。
	pub(in super::super) fn begins_gesture(&self, recognizer: &UIGestureRecognizer) -> bool {
		if !self.is_control_drag(recognizer) {
			return true;
		}

		let start = point(self.ivars().control_drag.start.get());
		let now = point(recognizer.locationInView(Some(self.text_view())));
		// Engine の処理中に尋ねられたら、部品に任せる。
		self.ivars()
			.events
			.with_host(self, |host| host.engine.control_yields(start, now))
			.unwrap_or(false)
	}

	/// 二つの認識器が同時に働いてよいか。
	///
	/// ポインターの重なりは、どの操作とも同時に受け取る。部品の上の指は、その部品の中の認識器とだけ
	/// 同時に認識し、認識したら中を取り消す。メニューが開いたボタンの指は取り上げない。
	pub(in super::super) fn recognizes_both(
		&self,
		recognizer: &UIGestureRecognizer,
		other: &UIGestureRecognizer,
	) -> bool {
		let other = match (
			self.is_control_drag(recognizer),
			self.is_control_drag(other),
		) {
			(true, _) => other,
			(_, true) => recognizer,
			_ => return true,
		};

		if other.downcast_ref::<UIHoverGestureRecognizer>().is_some() {
			return true;
		}

		let guard = self.ivars().control_drag.guard.borrow();

		match (other.view(), guard.as_ref()) {
			(Some(view), Some(guard)) => {
				view.isDescendantOfView(guard)
					&& !(guard.subviews().iter())
						.any(|part| part.downcast_ref::<UIButton>().is_some())
			}
			_ => false,
		}
	}

	/// 別の認識器が失敗するまで待つか。画面の端から戻る操作を、部品の上でも優先する。
	pub(in super::super) fn waits_for(
		&self,
		recognizer: &UIGestureRecognizer,
		other: &UIGestureRecognizer,
	) -> bool {
		self.is_control_drag(recognizer)
			&& other
				.downcast_ref::<UIScreenEdgePanGestureRecognizer>()
				.is_some()
	}

	/// 取り上げた指で UIKit が切り替えたスイッチなら、触れる前の値に戻して true を返す。
	///
	/// スイッチは、中の認識器を取り消されると、値を切り替えて知らせてくる。
	pub(super) fn revert_taken_switch(&self, sender: &AnyObject) -> bool {
		let drag = &self.ivars().control_drag;
		let Some(switch) = sender.downcast_ref::<UISwitch>() else {
			return false;
		};
		let held = drag.held.borrow();
		let Some((kept, on)) = held.as_ref() else {
			return false;
		};

		if !drag.taken.get() || !std::ptr::eq::<UISwitch>(&**kept, switch) {
			return false;
		}

		switch.setOn_animated(*on, false);
		true
	}

	/// 取り上げた指を、ほかの指と同じように Engine に渡す。
	pub(in super::super) fn control_dragged(&self, pan: &Pan) {
		let drag = &self.ivars().control_drag;
		let key = std::ptr::from_ref(pan).addr();
		let phase = match pan.state() {
			State::Began => {
				drag.taken.set(true);

				// 借りたまま取り消すと、部品からの知らせの途中でこの指を調べられない。
				let guard = drag.guard.borrow().clone();

				if let Some(guard) = guard {
					cancel_inside(&guard);
				}

				PointerPhase::Down
			}
			State::Changed => PointerPhase::Move,
			State::Ended => PointerPhase::Up,
			State::Cancelled | State::Failed => PointerPhase::Cancel,
			_ => return,
		};
		let (id, stale) = {
			let mut pointers = self.ivars().pointers.borrow_mut();
			// 前の指の終わりが届いていなければ、先に取り消す。
			let stale = match phase {
				PointerPhase::Down => pointers.take(key),
				_ => None,
			};
			let id = match phase {
				PointerPhase::Down => Some(pointers.begin(key)),
				PointerPhase::Move | PointerPhase::Leave => pointers.get(key),
				PointerPhase::Up | PointerPhase::Cancel => pointers.end(key),
			};
			let at = pan.locationInView(Some(self.text_view()));

			pointers.track(key, PointerKind::Touch, at.x as f32, at.y as f32);
			(id, stale)
		};
		let Some(id) = id else {
			return;
		};
		let event = move |phase, at: Point| PointerEvent {
			id: id.into(),
			kind: PointerKind::Touch,
			phase,
			x: at.x,
			y: at.y,
			button: PointerButton::Primary,
			modifiers: Modifiers::default(),
			pen: Default::default(),
		};
		let now = point(pan.locationInView(Some(self.text_view())));
		let start = point(drag.start.get());

		let is_end = matches!(phase, PointerPhase::Up | PointerPhase::Cancel);

		if is_end {
			drag.guard.take();
		}

		self.in_order(move |screen| {
			screen.drive_now(|host| {
				if let Some(lost) = stale {
					host.engine
						.handle(Event::Pointer(super::super::touch::cancel_event(lost)));
				}

				if phase == PointerPhase::Down {
					host.engine.take_control_press(event(phase, start));
					host.engine
						.handle(Event::Pointer(event(PointerPhase::Move, now)));
				} else {
					host.engine.handle(Event::Pointer(event(phase, now)));
				}
			});

			if is_end {
				screen.schedule_menu();
			}
		});
	}
}
