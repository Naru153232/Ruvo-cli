//! ウィンドウの出来事を Engine に渡す。
//!
//! 主な機能
//! - マウス、ホイール、タッチの受け渡し
//! - 大きさ、倍率、フォーカス、見えているかどうかの変化

use ruvo_platform::{
	Event, Point, PointerButton, PointerEvent, PointerKind, PointerPhase, WheelEvent,
};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent};

use super::keys;
use super::screen::Screen;
#[cfg(feature = "development")]
use super::status::Press;

/// マウスの pointerId。マウスは常に1つの点として扱う。
const MOUSE: u64 = 1;
/// 指の番号に足す値。マウスの番号と重ならないようにする。
const FIRST_TOUCH: u64 = 2;
/// 行単位で届くホイールの、1行あたりのピクセル数。3行分の文字の高さにあたる。
const LINE: f32 = 48.0;

impl Screen {
	/// 描画と終了を除く、ウィンドウの出来事を処理する。
	pub fn handle(&mut self, event: WindowEvent) {
		match event {
			WindowEvent::Resized(size) => self.resized(size),
			WindowEvent::ScaleFactorChanged { scale_factor, .. } => self.rescaled(scale_factor),
			WindowEvent::Focused(focused) => self.set_focused(focused),
			WindowEvent::Occluded(hidden) => self.set_hidden(hidden),
			WindowEvent::CursorMoved { position, .. } => {
				self.cursor = self.logical(position);
				self.mouse(PointerPhase::Move, self.buttons.current());
			}
			WindowEvent::CursorLeft { .. } => self.mouse_left(),
			WindowEvent::MouseInput { state, button, .. } => self.mouse_button(state, button),
			WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
			WindowEvent::Touch(touch) => self.touch(touch),
			WindowEvent::ModifiersChanged(modifiers) => {
				self.modifiers = keys::modifiers(modifiers.state());
			}
			// 入力を受けた時点で押されていたキーは、このアプリに向けて押したものではない。
			WindowEvent::KeyboardInput {
				event,
				is_synthetic,
				..
			} if !is_synthetic || !event.state.is_pressed() => self.key(&event),
			WindowEvent::Ime(event) => self.ime(event),
			_ => {}
		}
	}

	/// 物理ピクセルの位置を論理ピクセルに直す。
	fn logical(&self, position: PhysicalPosition<f64>) -> Point {
		let position = position.to_logical::<f32>(self.scale);

		Point {
			x: position.x,
			y: position.y,
		}
	}

	/// 今の位置のマウスのイベントを渡す。
	fn mouse(&mut self, phase: PointerPhase, button: PointerButton) {
		let pointer = PointerEvent {
			id: MOUSE,
			kind: PointerKind::Mouse,
			phase,
			x: self.cursor.x,
			y: self.cursor.y,
			button,
			modifiers: self.modifiers,
			pen: Default::default(),
		};

		self.drive(|host| host.engine.handle(Event::Pointer(pointer)));
	}

	/// ウィンドウの外に出た。押している間は、離すまで追い続ける。
	fn mouse_left(&mut self) {
		if !self.buttons.is_held() {
			self.mouse(PointerPhase::Leave, PointerButton::default());
		}
	}

	/// ボタンを押したか離したことを伝える。
	fn mouse_button(&mut self, state: ElementState, button: MouseButton) {
		let button = match button {
			MouseButton::Left => PointerButton::Primary,
			MouseButton::Middle => PointerButton::Middle,
			MouseButton::Right => PointerButton::Secondary,
			_ => return,
		};

		if state == ElementState::Pressed {
			if self.status.covers() {
				if button == PointerButton::Primary {
					self.press_status(self.cursor.x, self.cursor.y);
				}

				return;
			}

			if self.buttons.press(button) {
				// 変換中に別の場所を押したら、その時点の文字で確定する。
				self.commit_composing();
				self.mouse(PointerPhase::Down, button);
			}

			return;
		}

		if !self.buttons.release(button) {
			return;
		}

		self.mouse(PointerPhase::Up, button);

		// 外で離した場合、押している間に見送った「外へ出た」をここで伝える。
		if !self.contains(self.cursor) {
			self.mouse(PointerPhase::Leave, PointerButton::default());
		}
	}

	/// エラーの画面のボタンを押す。
	fn press_status(&mut self, x: f32, y: f32) {
		match self.status.press(x, y) {
			#[cfg(feature = "development")]
			Some(Press::Reload) => {
				if let Some(connection) = &self.connection {
					connection.request_reload();
				}
			}
			Some(_) => {}
			None => return,
		}

		self.clock.request_frame();
	}

	/// スクロールを渡す。winit は中身の動く向きを正とするので、符号を反対にする。
	fn wheel(&mut self, delta: MouseScrollDelta) {
		let (x, y) = match delta {
			MouseScrollDelta::LineDelta(x, y) => {
				let (x, y) = turn(x, y, self.modifiers.shift);

				(x * LINE, y * LINE)
			}
			MouseScrollDelta::PixelDelta(distance) => {
				let distance = self.logical(distance);

				(distance.x, distance.y)
			}
		};

		if (x, y) == (0.0, 0.0) {
			return;
		}

		let wheel = WheelEvent {
			x: self.cursor.x,
			y: self.cursor.y,
			delta_x: -x,
			delta_y: -y,
		};

		self.drive(|host| host.engine.handle(Event::Wheel(wheel)));
	}

	/// 指の動きを渡す。
	fn touch(&mut self, touch: Touch) {
		let point = self.logical(touch.location);
		let phase = match touch.phase {
			TouchPhase::Started => PointerPhase::Down,
			TouchPhase::Moved => PointerPhase::Move,
			TouchPhase::Ended => PointerPhase::Up,
			TouchPhase::Cancelled => PointerPhase::Cancel,
		};
		let pointer = PointerEvent {
			id: touch.id.saturating_add(FIRST_TOUCH),
			kind: PointerKind::Touch,
			phase,
			x: point.x,
			y: point.y,
			button: PointerButton::Primary,
			modifiers: self.modifiers,
			pen: Default::default(),
		};

		if self.status.covers() {
			if phase == PointerPhase::Down {
				self.press_status(point.x, point.y);
			}

			return;
		}

		if phase == PointerPhase::Down {
			self.commit_composing();
		}

		self.drive(|host| host.engine.handle(Event::Pointer(pointer)));
	}
}

/// Shift を押している間、縦だけのホイールを横の動きに変える。
///
/// もともと横に動かせるホイールは、そのまま使う。
fn turn(x: f32, y: f32, shift: bool) -> (f32, f32) {
	if shift && x == 0.0 { (y, 0.0) } else { (x, y) }
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Shift を押したときの縦のホイールだけが、横の動きになる。
	#[test]
	fn turns_wheel_with_shift() {
		assert_eq!(turn(0.0, 1.0, false), (0.0, 1.0));
		assert_eq!(turn(0.0, 1.0, true), (1.0, 0.0));
		assert_eq!(turn(-1.0, 0.0, true), (-1.0, 0.0));
	}
}
