//! 画面に触れない操作を Engine に渡す。
//!
//! 主な機能
//! - トラックパッドとマウスのホイールによるスクロール
//! - ポインターを重ねたときと、画面から外れたときの通知

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, sel};
use objc2_core_foundation::CGPoint;
use objc2_foundation::NSArray;
use objc2_ui_kit::{
	UIGestureRecognizer, UIGestureRecognizerState as State, UIHoverGestureRecognizer as Hover,
	UIPanGestureRecognizer as Pan, UIScrollTypeMask,
};
use ruvo_platform::{
	Event, Modifiers, Point, PointerButton, PointerEvent, PointerKind, PointerPhase, WheelEvent,
	WheelPhase,
};

use super::controller::RootController;

/// 重ねているだけのポインターの番号。押している間の番号は 1 から始まるので重ならない。
const HOVER_ID: u64 = 0;

impl RootController {
	/// スクロールとポインターの認識器を、描画面に取り付ける。
	pub fn watch_indirect_input(&self) {
		let view = self.text_view();
		// SAFETY: 同じメインスレッドで生存中のコントローラーを非所有のターゲットにする。
		// 認識器はビューが保持し、引数一個のメソッドを同じクラスに定義している。
		let (pan, hover): (Retained<Pan>, Retained<Hover>) = unsafe {
			(
				Pan::initWithTarget_action(
					Pan::alloc(self.mtm()),
					Some(self),
					Some(sel!(ruvoScroll:)),
				),
				Hover::initWithTarget_action(
					Hover::alloc(self.mtm()),
					Some(self),
					Some(sel!(ruvoHover:)),
				),
			)
		};

		pan.setAllowedScrollTypesMask(UIScrollTypeMask::All);
		// 指とペンは touch.rs が扱う。同じ操作を二重に受け取らない。
		pan.setAllowedTouchTypes(&NSArray::new());

		// 弱参照される。片方が許せば、二つの認識器は同時に働く。
		hover.setDelegate(Some(ProtocolObject::from_ref(self)));

		view.addGestureRecognizer(&pan);
		view.addGestureRecognizer(&hover);
	}

	/// 前回からの移動量と、離したときの速さを渡す。
	///
	/// 内容が指に付いて動く向きなので、符号を逆にする。慣性は OS が送らないため Engine に任せる。
	pub(super) fn scrolled(&self, pan: &Pan) {
		let view = self.text_view();
		let state = pan.state();
		let moved = pan.translationInView(Some(view));
		let point = pan.locationInView(Some(view));
		let speed = pan.velocityInView(Some(view));
		let (x, y) = (point.x as f32, point.y as f32);

		pan.setTranslation_inView(CGPoint::ZERO, Some(view));

		self.drive(move |host| {
			let engine = &mut host.engine;

			if state == State::Began {
				engine.handle(Event::WheelPhase(WheelPhase::Began));
			}

			if moved.x != 0.0 || moved.y != 0.0 {
				engine.handle(Event::Wheel(WheelEvent {
					x,
					y,
					delta_x: -moved.x as f32,
					delta_y: -moved.y as f32,
				}));
			}

			match state {
				// UIKit の速さは1秒あたりで届く。
				State::Ended => engine.throw_wheel(
					Point { x, y },
					Point {
						x: (-speed.x / 1000.0) as f32,
						y: (-speed.y / 1000.0) as f32,
					},
				),
				State::Cancelled | State::Failed => {
					engine.handle(Event::WheelPhase(WheelPhase::Ended));
				}
				_ => {}
			}
		});
	}

	/// 重ねた位置か、外れたことを渡す。
	pub(super) fn hovered(&self, hover: &UIGestureRecognizer) {
		let phase = match hover.state() {
			State::Began | State::Changed => PointerPhase::Move,
			State::Ended | State::Cancelled => PointerPhase::Leave,
			_ => return,
		};
		let point = hover.locationInView(Some(self.text_view()));

		self.send(Event::Pointer(PointerEvent {
			id: HOVER_ID,
			kind: PointerKind::Mouse,
			phase,
			x: point.x as f32,
			y: point.y as f32,
			button: PointerButton::Primary,
			modifiers: Modifiers::default(),
			pen: Default::default(),
		}));
	}
}
