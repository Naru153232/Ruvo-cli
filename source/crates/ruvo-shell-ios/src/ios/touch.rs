//! タッチを Engine のポインターイベントへ直す。
//!
//! 主な機能
//! - 指ごとの番号の付与
//! - 指、ペン、マウスの区別

use objc2::DefinedClass;
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIEvent, UIEventButtonMask, UITouch, UITouchType, UIView};
use ruvo_platform::{
	Event, Modifiers, PenInput, PointerButton, PointerEvent, PointerKind, PointerPhase,
};

use super::controller::RootController;
use super::keyboard;

impl RootController {
	/// 同時に変化した指をまとめて Engine に渡す。
	pub fn touches(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: PointerPhase) {
		let modifiers = event.map_or_else(Modifiers::default, |event| {
			keyboard::modifiers(event.modifierFlags())
		});
		let secondary =
			event.is_some_and(|event| event.buttonMask().contains(UIEventButtonMask::Secondary));
		let mut events = Vec::with_capacity(touches.len());

		for touch in touches {
			let Some(id) = self.pointer_id(&touch, phase) else {
				continue;
			};
			let point = touch.locationInView(Some(self.text_view()));

			events.push(PointerEvent {
				id: id.into(),
				kind: kind(&touch),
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
					host.engine.handle(Event::Pointer(event));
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
