//! タッチを Engine のポインターイベントへ直す。
//!
//! 主な機能
//! - 指ごとの番号の付与
//! - 指、ペン、マウスの区別
//! - 離れた知らせが届かなかった指の取り消し

use objc2::DefinedClass;
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIEvent, UIEventButtonMask, UITouch, UITouchType, UIView};
use ruvo_platform::{
	Event, Modifiers, PenInput, PointerButton, PointerEvent, PointerKind, PointerPhase,
};
use ruvo_shell_ios::pointers::Lost;

use super::controller::RootController;
use super::keyboard;

impl RootController {
	/// 同時に変化した指をまとめて Engine に渡す。
	pub fn touches(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: PointerPhase) {
		// UIKit の外側タップはメニュー自身が処理する。描画面へ届いた次の指は新しい操作。
		if phase == PointerPhase::Down {
			self.finish_closed_menu();
		}
		let modifiers = event.map_or_else(Modifiers::default, |event| {
			keyboard::modifiers(event.modifierFlags())
		});
		let secondary =
			event.is_some_and(|event| event.buttonMask().contains(UIEventButtonMask::Secondary));
		let mut events = Vec::with_capacity(touches.len());

		// 取り消しは、新しい指の Down より先に渡す。
		events.extend(
			self.lost_pointers(touches, event)
				.into_iter()
				.map(cancel_event),
		);

		for touch in touches {
			let key = std::ptr::from_ref::<UITouch>(&touch).addr();

			if phase == PointerPhase::Down {
				let stale = self.ivars().pointers.borrow_mut().take(key);

				events.extend(stale.map(cancel_event));
			}

			let Some(id) = self.pointer_id(&touch, phase) else {
				continue;
			};
			let point = touch.locationInView(Some(self.text_view()));
			let kind = kind(&touch);

			// 離れた指は対応が消えているので、何もしない。
			self.ivars()
				.pointers
				.borrow_mut()
				.track(key, kind, point.x as f32, point.y as f32);

			if super::trace::enabled() {
				super::trace::log(format_args!(
					"touch {phase:?} id={id} x={:.1} y={:.1} at={:.6}",
					point.x,
					point.y,
					touch.timestamp()
				));
			}

			events.push(PointerEvent {
				id: id.into(),
				kind,
				phase,
				x: point.x as f32,
				y: point.y as f32,
				button: if secondary {
					PointerButton::Secondary
				} else {
					PointerButton::Primary
				},
				modifiers,
				pen: pen(&touch, self.text_view()),
			});
		}

		// Ruvo の入力欄と同じく、ほかの所を押したら編集をやめる。動かした指は 0 回と数える。
		let is_tap = touches.iter().any(|touch| touch.tapCount() > 0);

		self.in_order(move |screen| {
			screen.drive_now(|host| {
				for event in events {
					let started = super::trace::enabled().then(super::trace::now);
					let phase = event.phase;

					host.engine.handle(Event::Pointer(event));

					// PanResponder の取得と JS の更新は、この中で行う。
					if let Some(started) = started {
						super::trace::log(format_args!(
							"handled {phase:?} {:.2}ms needs_frame={}",
							super::trace::millis(started),
							host.engine.needs_frame()
						));
					}
				}
			});

			if phase == PointerPhase::Up {
				screen.text_view().show_keyboard();

				if is_tap {
					screen.leave_search();
				}
			}

			if matches!(phase, PointerPhase::Up | PointerPhase::Cancel) {
				screen.schedule_menu();
			}
		});
	}

	/// いま触れている指の一覧にない指を返す。認識器から受け持った指は、認識器の状態で終える。
	///
	/// 一覧にある離れた指は、このあと `touchesEnded` などで届くので取り消さない。
	fn lost_pointers(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) -> Vec<Lost> {
		let Some(all) = event.and_then(UIEvent::allTouches) else {
			return Vec::new();
		};

		// ポインターの知らせには、指が含まれないことがある。
		if (touches.iter()).any(|touch| kind(&touch) == PointerKind::Mouse) {
			return Vec::new();
		}

		let live: Vec<usize> = (all.iter().chain(touches.iter()))
			.map(|touch| std::ptr::from_ref::<UITouch>(&touch).addr())
			.collect();
		let drag = self.control_drag_key();

		(self.ivars().pointers.borrow_mut())
			.take_lost(|key| live.contains(&key) || Some(key) == drag)
	}

	/// 指の番号を返す。触れ始めを受け取っていない指は `None`。
	fn pointer_id(&self, touch: &UITouch, phase: PointerPhase) -> Option<u32> {
		let key = std::ptr::from_ref(touch).addr();
		let mut pointers = self.ivars().pointers.borrow_mut();

		match phase {
			PointerPhase::Down => Some(pointers.begin(key)),
			PointerPhase::Move | PointerPhase::Leave => pointers.get(key),
			PointerPhase::Up | PointerPhase::Cancel => pointers.end(key),
		}
	}
}

/// 届かなかった指の取り消しを、最後の位置で作る。
pub(super) fn cancel_event(lost: Lost) -> PointerEvent {
	PointerEvent {
		id: lost.id.into(),
		kind: lost.kind,
		phase: PointerPhase::Cancel,
		x: lost.x,
		y: lost.y,
		button: PointerButton::Primary,
		modifiers: Modifiers::default(),
		pen: PenInput::default(),
	}
}

/// 触れたものの種類を返す。
fn kind(touch: &UITouch) -> PointerKind {
	match touch.r#type() {
		UITouchType::Pencil => PointerKind::Pen,
		UITouchType::IndirectPointer => PointerKind::Mouse,
		_ => PointerKind::Touch,
	}
}

/// ペンの筆圧と傾きを返す。ペン以外は0にする。
fn pen(touch: &UITouch, view: &UIView) -> PenInput {
	if touch.r#type() != UITouchType::Pencil {
		return PenInput::default();
	}

	let strongest = touch.maximumPossibleForce();
	let pressure = match strongest > 0.0 {
		true => touch.force() / strongest,
		false => 0.0,
	};

	PenInput::from_angles(
		pressure as f32,
		touch.altitudeAngle() as f32,
		touch.azimuthAngleInView(Some(view)) as f32,
	)
}
