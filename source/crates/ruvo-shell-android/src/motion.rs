//! タッチ、ペン、マウスの操作を、Engine のポインターに直す。
//!
//! 主な機能
//! - 触れてから離れるまで変わらず、使い回さない番号の割り当て
//! - 複数の指のうち、変化したものだけの通知
//! - マウスのボタン、ホバー、ホイールの変換
//!
//! 定数は android.view.MotionEvent の公開定数で、変更されない。

use std::f32::consts::FRAC_PI_2;

use ruvo_platform::{
	Modifiers, PenInput, PointerButton, PointerEvent, PointerKind, PointerPhase, WheelEvent,
};

pub(crate) const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_MOVE: i32 = 2;
const ACTION_CANCEL: i32 = 3;
const ACTION_POINTER_DOWN: i32 = 5;
const ACTION_POINTER_UP: i32 = 6;
const ACTION_HOVER_MOVE: i32 = 7;
const ACTION_HOVER_ENTER: i32 = 9;
const ACTION_HOVER_EXIT: i32 = 10;
const ACTION_BUTTON_PRESS: i32 = 11;
const ACTION_BUTTON_RELEASE: i32 = 12;

const TOOL_STYLUS: i32 = 2;
const TOOL_MOUSE: i32 = 3;
const TOOL_ERASER: i32 = 4;

/// マウスのボタンの値と、Engine での名前。
const BUTTONS: [(i32, PointerButton); 3] = [
	(1, PointerButton::Primary),
	(2, PointerButton::Secondary),
	(4, PointerButton::Middle),
];

/// マウスは常に1つなので番号を固定する。指には 2 以降を使う。
const MOUSE_ID: u64 = 1;

/// 1回の MotionEvent から読んだ値。位置は物理ピクセル。
#[derive(Debug, Clone, Default)]
pub struct Motion {
	/// 指の番号を除いた動作（`getActionMasked`）。
	pub action: i32,
	/// 動作の対象になった指の、`pointers` の中での位置。
	pub index: usize,
	/// 今押されているボタン。
	pub buttons: i32,
	/// 押した、または離したボタン。
	pub action_button: i32,
	/// 手のひらなどと判定されて取り消された。
	pub canceled: bool,
	pub modifiers: Modifiers,
	pub density: f32,
	/// ビューの大きさ。
	pub size: (f32, f32),
	pub pointers: Vec<Pointer>,
}

/// 触れている指、ペン、またはマウスの1点。
#[derive(Debug, Clone, Copy)]
pub struct Pointer {
	/// Android の番号。離れると、すぐ次の指に使われる。
	pub id: i32,
	pub tool: i32,
	pub x: f32,
	pub y: f32,
	pub pen: PenInput,
}

/// 触れている指。
#[derive(Debug, Clone, Copy)]
struct Touch {
	android_id: i32,
	tool: i32,
	id: u64,
	x: f32,
	y: f32,
	pen: PenInput,
}

/// 触れている指と、押されているボタンの記録。
#[derive(Debug, Default)]
pub struct Pointers {
	touches: Vec<Touch>,
	issued: u64,
	mouse_buttons: i32,
}

impl Pointers {
	/// 触れている指があるかを返す。
	pub fn is_touching(&self) -> bool {
		!self.touches.is_empty()
	}

	/// 操作を Engine のイベントに直す。変化がなければ空になる。
	pub fn translate(&mut self, motion: &Motion) -> Vec<PointerEvent> {
		if motion.density <= 0.0 {
			return Vec::new();
		}

		match motion.pointers.first() {
			Some(pointer) if pointer.tool == TOOL_MOUSE => self.mouse(motion, *pointer),
			Some(_) => self.touch(motion),
			None => Vec::new(),
		}
	}

	/// 指とペンの操作を直す。
	fn touch(&mut self, motion: &Motion) -> Vec<PointerEvent> {
		let target = motion.pointers.get(motion.index).copied();

		match motion.action {
			// 最初の指が触れたのに残っている指は、離した通知が届かなかったものである。
			ACTION_DOWN => {
				let mut events = self.abandon(motion);

				events.extend(target.map(|p| self.begin(motion, p)));
				events
			}
			ACTION_POINTER_DOWN => target.map(|p| self.begin(motion, p)).into_iter().collect(),
			ACTION_MOVE => self.moved(motion),
			ACTION_UP | ACTION_POINTER_UP => {
				let phase = if motion.canceled {
					PointerPhase::Cancel
				} else {
					PointerPhase::Up
				};

				target
					.and_then(|p| self.end(motion, p, phase))
					.into_iter()
					.collect()
			}
			ACTION_CANCEL => motion
				.pointers
				.iter()
				.filter_map(|p| self.end(motion, *p, PointerPhase::Cancel))
				.collect(),
			_ => Vec::new(),
		}
	}

	/// 残っている指の記録をすべて消し、最後の位置で取り消したことを通知する。
	fn abandon(&mut self, motion: &Motion) -> Vec<PointerEvent> {
		let left = std::mem::take(&mut self.touches);

		left.into_iter()
			.map(|touch| {
				let pointer = Pointer {
					id: touch.android_id,
					tool: touch.tool,
					x: touch.x,
					y: touch.y,
					pen: touch.pen,
				};

				event(motion, pointer, touch.id, PointerPhase::Cancel)
			})
			.collect()
	}

	/// 触れ始めた指に新しい番号を割り当てる。
	fn begin(&mut self, motion: &Motion, pointer: Pointer) -> PointerEvent {
		self.touches.retain(|touch| touch.android_id != pointer.id);
		self.issued += 1;
		let id = MOUSE_ID + self.issued;

		self.touches.push(Touch {
			android_id: pointer.id,
			tool: pointer.tool,
			id,
			x: pointer.x,
			y: pointer.y,
			pen: pointer.pen,
		});
		event(motion, pointer, id, PointerPhase::Down)
	}

	/// 位置か筆圧が変わった指だけを通知する。
	fn moved(&mut self, motion: &Motion) -> Vec<PointerEvent> {
		let mut events = Vec::new();

		for pointer in &motion.pointers {
			let touch = self.touches.iter_mut().find(|t| t.android_id == pointer.id);
			let Some(touch) = touch else {
				continue;
			};

			if (touch.x, touch.y, touch.pen) != (pointer.x, pointer.y, pointer.pen) {
				(touch.x, touch.y, touch.pen) = (pointer.x, pointer.y, pointer.pen);
				events.push(event(motion, *pointer, touch.id, PointerPhase::Move));
			}
		}

		events
	}

	/// 離れた指の記録を消して通知する。知らない指なら `None`。
	fn end(
		&mut self,
		motion: &Motion,
		pointer: Pointer,
		phase: PointerPhase,
	) -> Option<PointerEvent> {
		let index = self
			.touches
			.iter()
			.position(|touch| touch.android_id == pointer.id)?;
		let id = self.touches.swap_remove(index).id;

		Some(event(motion, pointer, id, phase))
	}

	/// マウスの操作を直す。
	///
	/// 最初のボタンは DOWN と BUTTON_PRESS の両方で届き、2つ目以降は BUTTON_PRESS だけで
	/// 届く。どちらでも1回だけ伝わるよう、押したボタンを覚えておく。
	fn mouse(&mut self, motion: &Motion, pointer: Pointer) -> Vec<PointerEvent> {
		let single = |phase| vec![event(motion, pointer, MOUSE_ID, phase)];

		match motion.action {
			// `adb shell input mouse` のように、ボタンの情報がない場合は主ボタンとみなす。
			ACTION_DOWN => self.press(motion, pointer, motion.buttons.max(1)),
			ACTION_BUTTON_PRESS => self.press(motion, pointer, motion.action_button),
			ACTION_BUTTON_RELEASE => {
				self.release(motion, pointer, motion.action_button, PointerPhase::Up)
			}
			ACTION_UP => self.release(motion, pointer, !0, PointerPhase::Up),
			ACTION_CANCEL => self.release(motion, pointer, !0, PointerPhase::Cancel),
			ACTION_MOVE | ACTION_HOVER_MOVE | ACTION_HOVER_ENTER => single(PointerPhase::Move),
			// ボタンを押す直前にも、画面の中で HOVER_EXIT が届く。
			ACTION_HOVER_EXIT if !inside(motion, pointer) => single(PointerPhase::Leave),
			_ => Vec::new(),
		}
	}

	/// まだ押していないボタンを、押されたとして通知する。
	fn press(&mut self, motion: &Motion, pointer: Pointer, buttons: i32) -> Vec<PointerEvent> {
		let new = buttons & !self.mouse_buttons;

		self.mouse_buttons |= new;
		button_events(motion, pointer, new, PointerPhase::Down)
	}

	/// 押しているボタンを、離されたとして通知する。
	fn release(
		&mut self,
		motion: &Motion,
		pointer: Pointer,
		buttons: i32,
		phase: PointerPhase,
	) -> Vec<PointerEvent> {
		let released = buttons & self.mouse_buttons;

		self.mouse_buttons &= !released;
		button_events(motion, pointer, released, phase)
	}
}

/// ボタンごとにイベントを作る。戻るボタンなど、Engine にないものは除く。
fn button_events(
	motion: &Motion,
	pointer: Pointer,
	buttons: i32,
	phase: PointerPhase,
) -> Vec<PointerEvent> {
	BUTTONS
		.iter()
		.filter(|(mask, _)| buttons & mask != 0)
		.map(|(_, button)| PointerEvent {
			button: *button,
			..event(motion, pointer, MOUSE_ID, phase)
		})
		.collect()
}

/// 点がビューの中にあるかを返す。
fn inside(motion: &Motion, pointer: Pointer) -> bool {
	(0.0..motion.size.0).contains(&pointer.x) && (0.0..motion.size.1).contains(&pointer.y)
}

/// 論理ピクセルのイベントを作る。
fn event(motion: &Motion, pointer: Pointer, id: u64, phase: PointerPhase) -> PointerEvent {
	PointerEvent {
		id,
		kind: match pointer.tool {
			TOOL_MOUSE => PointerKind::Mouse,
			TOOL_STYLUS | TOOL_ERASER => PointerKind::Pen,
			_ => PointerKind::Touch,
		},
		phase,
		x: pointer.x / motion.density,
		y: pointer.y / motion.density,
		button: PointerButton::Primary,
		modifiers: motion.modifiers,
		pen: pointer.pen,
	}
}

/// ペンの筆圧と傾きを直す。ペン以外は0にする。
///
/// `tilt` は画面に垂直な状態からの角度、`orientation` は上を0として時計回りに測った向き。
pub fn pen(tool: i32, pressure: f32, tilt: f32, orientation: f32) -> PenInput {
	match tool {
		TOOL_STYLUS | TOOL_ERASER => {
			PenInput::from_angles(pressure, FRAC_PI_2 - tilt, orientation + FRAC_PI_2)
		}
		_ => PenInput::default(),
	}
}

/// ホイールの回転を直す。`factor` は回転1つあたりの物理ピクセル数。
///
/// Android は上と右の回転を正とし、Engine は下と右への移動を正とする。
pub fn wheel(
	position: (f32, f32),
	rotation: (f32, f32),
	factor: (f32, f32),
	density: f32,
) -> WheelEvent {
	WheelEvent {
		x: position.0 / density,
		y: position.1 / density,
		delta_x: rotation.0 * factor.0 / density,
		delta_y: -rotation.1 * factor.1 / density,
	}
}
