//! マウス、指、ペンのメッセージを Engine に渡す。
//!
//! 主な機能
//! - マウスの位置、ボタン、ホイールの受け渡し
//! - 複数の指とペンの受け渡し
//! - カーソルの形の維持

use ruvo_platform::{
	Event, Modifiers, PointerButton, PointerEvent, PointerKind, PointerPhase, WheelEvent,
};
use ruvo_shell_windows::wheel;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
	GetFocus, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Input::Pointer::{
	GetPointerInfo, POINTER_FLAG_CANCELED, POINTER_FLAG_SECONDBUTTON, POINTER_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::cursor;
use super::keyboard::modifiers;
use super::settings::parameter;
use super::window::{Window, high, low};

/// マウスの pointerId。マウスは常に1つの点として扱う。
const MOUSE: u64 = 1;

/// 指とペンの番号に足す値。OS が付ける小さい番号が、マウスと重ならないようにする。
const CONTACT: u64 = 1 << 32;

/// ウィンドウの外を表す位置。
const OUTSIDE: POINT = POINT { x: -1, y: -1 };

/// 触れている指かペン。
#[derive(Clone, Copy)]
pub struct Contact {
	id: u32,
	event: PointerEvent,
}

/// `lparam` に入った2つの16ビットの座標を読む。画面が複数あると負になることがある。
fn position(lparam: LPARAM) -> POINT {
	let part = |value: u32| i32::from(value as u16 as i16);

	POINT {
		x: part(low(lparam.0 as usize)),
		y: part(high(lparam.0 as usize)),
	}
}

impl Window {
	/// ポインターのメッセージなら処理する。違えば `None`。
	pub fn pointer_message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
		match message {
			WM_MOUSEMOVE => self.move_mouse(lparam),
			WM_LBUTTONDOWN => self.press(PointerButton::Primary, lparam),
			WM_RBUTTONDOWN => self.press(PointerButton::Secondary, lparam),
			WM_MBUTTONDOWN => self.press(PointerButton::Middle, lparam),
			WM_LBUTTONUP => self.release(PointerButton::Primary, lparam),
			WM_RBUTTONUP => self.release(PointerButton::Secondary, lparam),
			WM_MBUTTONUP => self.release(PointerButton::Middle, lparam),
			WM_MOUSELEAVE => self.leave_mouse(),
			WM_CAPTURECHANGED => self.lose_capture(),
			WM_MOUSEWHEEL => self.wheel(wparam, lparam, false),
			WM_MOUSEHWHEEL => self.wheel(wparam, lparam, true),
			WM_SETCURSOR if low(lparam.0 as usize) == HTCLIENT => {
				cursor::show(self.cursor.get());
				return Some(LRESULT(1));
			}
			WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERLEAVE => {
				return self.contact(message, low(wparam.0));
			}
			WM_POINTERCAPTURECHANGED => self.cancel_contact(low(wparam.0)),
			_ => return None,
		}

		Some(LRESULT(0))
	}

	/// 物理ピクセルの位置を、論理ピクセルに直す。
	fn logical(&self, point: POINT) -> (f32, f32) {
		let scale = self.scale();

		(point.x as f32 / scale, point.y as f32 / scale)
	}

	/// マウスのイベントを渡す。
	fn mouse(&self, phase: PointerPhase, button: PointerButton, point: POINT) {
		let (x, y) = self.logical(point);
		let event = PointerEvent {
			id: MOUSE,
			kind: PointerKind::Mouse,
			phase,
			x,
			y,
			button,
			modifiers: modifiers(),
			pen: Default::default(),
		};

		self.drive(|host| host.engine.handle(Event::Pointer(event)));
	}

	/// 動いたことを伝え、外へ出たときの通知を頼む。
	fn move_mouse(&self, lparam: LPARAM) {
		let button = self.buttons.borrow().current();

		if !self.tracking.get() {
			let mut request = TRACKMOUSEEVENT {
				cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
				dwFlags: TME_LEAVE,
				hwndTrack: self.handle.get(),
				dwHoverTime: 0,
			};

			// SAFETY: 自分のウィンドウについて頼む。引数は呼び出しの間有効である。
			let result = unsafe { TrackMouseEvent(&mut request) };

			self.tracking.set(result.is_ok());
		}

		self.mouse(PointerPhase::Move, button, position(lparam));
	}

	/// 外へ出たことを伝える。押している間は、離すまで追い続ける。
	fn leave_mouse(&self) {
		let is_held = self.buttons.borrow().is_held();

		self.tracking.set(false);

		if !is_held {
			self.mouse(PointerPhase::Leave, PointerButton::Primary, OUTSIDE);
		}
	}

	/// ボタンを押したことを伝え、外で離しても届くようにする。
	fn press(&self, button: PointerButton, lparam: LPARAM) {
		let is_first = self.buttons.borrow_mut().press(button);

		if !is_first {
			return;
		}

		// クリックでキャレットが動く前に、変換中の文字を確定する。
		self.commit_composing();
		self.take_focus();

		// SAFETY: 自分のウィンドウを、このスレッドのマウスの届け先にする。
		unsafe { SetCapture(self.handle.get()) };
		self.mouse(PointerPhase::Down, button, position(lparam));
	}

	/// 重ねた部品がキーボードの入力先なら、画面を押したときに取り戻す。
	fn take_focus(&self) {
		// SAFETY: このスレッドの入力先を調べ、自分のウィンドウに移すだけである。
		unsafe {
			if GetFocus() != self.handle.get() {
				let _ = SetFocus(Some(self.handle.get()));
			}
		}
	}

	/// ボタンを離したことを伝える。
	fn release(&self, button: PointerButton, lparam: LPARAM) {
		let point = position(lparam);
		let (width, height) = self.client_size();
		let is_released = self.buttons.borrow_mut().release(button);

		if !is_released {
			return;
		}

		// SAFETY: press で始めた届け先の指定を終える。先に離したと記録したので、取り消しにはならない。
		let _ = unsafe { ReleaseCapture() };

		self.mouse(PointerPhase::Up, button, point);

		// 外で離した場合、押している間に見送った「外へ出た」をここで伝える。
		if point.x < 0 || point.y < 0 || point.x >= width || point.y >= height {
			self.mouse(PointerPhase::Leave, PointerButton::Primary, point);
		}
	}

	/// 押している途中で、ほかのウィンドウやメニューにマウスを取られた。
	fn lose_capture(&self) {
		let held = self.buttons.borrow_mut().cancel();

		if let Some(button) = held {
			self.mouse(PointerPhase::Cancel, button, OUTSIDE);
		}
	}

	/// スクロールを渡す。Engine では右と下が正になる。
	fn wheel(&self, wparam: WPARAM, lparam: LPARAM, is_horizontal: bool) {
		let delta = high(wparam.0) as u16 as i16;
		let (width, height) = self.client_size();
		let (action, page) = if is_horizontal {
			(SPI_GETWHEELSCROLLCHARS, width)
		} else {
			(SPI_GETWHEELSCROLLLINES, height)
		};
		// SAFETY: どちらの項目も、32ビットの数を1つ書き込む。
		let lines = unsafe { parameter(action, 0, 3u32) }.unwrap_or(3);
		let distance = wheel::pixels(delta, lines, page as f32 / self.scale());
		// 縦のホイールは、奥へ回すと正になる。Shift を押している間は横に動かす。
		let (delta_x, delta_y) = if is_horizontal {
			(distance, 0.0)
		} else if modifiers().shift {
			(-distance, 0.0)
		} else {
			(0.0, -distance)
		};
		let mut point = position(lparam);

		// SAFETY: 書き込み先は有効な POINT である。ホイールの位置だけは、画面全体の座標で届く。
		let _ = unsafe { ScreenToClient(self.handle.get(), &mut point) };
		let (x, y) = self.logical(point);
		let event = WheelEvent {
			x,
			y,
			delta_x,
			delta_y,
		};

		self.drive(|host| host.engine.handle(Event::Wheel(event)));
	}

	/// 指かペンを渡す。マウスなら `None` を返し、標準の処理に任せる。
	fn contact(&self, message: u32, id: u32) -> Option<LRESULT> {
		let mut info = POINTER_INFO::default();

		// SAFETY: 書き込み先は有効な POINTER_INFO である。番号が古ければ失敗する。
		unsafe { GetPointerInfo(id, &mut info) }.ok()?;

		let kind = match info.pointerType {
			PT_TOUCH => PointerKind::Touch,
			PT_PEN => PointerKind::Pen,
			_ => return None,
		};
		let has_flag = |flag: u32| info.pointerFlags.0 & flag != 0;
		let held = self
			.contacts
			.borrow()
			.iter()
			.find(|contact| contact.id == id)
			.copied();
		let phase = match message {
			WM_POINTERDOWN => PointerPhase::Down,
			WM_POINTERUP if has_flag(POINTER_FLAG_CANCELED.0) => PointerPhase::Cancel,
			WM_POINTERUP => PointerPhase::Up,
			// 指は離すと画面から消えるので、外へ出たことを伝えるのはペンだけでよい。
			WM_POINTERLEAVE if kind == PointerKind::Pen && held.is_none() => PointerPhase::Leave,
			WM_POINTERLEAVE => return Some(LRESULT(0)),
			_ => PointerPhase::Move,
		};
		let is_barrel = kind == PointerKind::Pen && has_flag(POINTER_FLAG_SECONDBUTTON.0);
		let button = match held {
			Some(contact) => contact.event.button,
			None if is_barrel && phase == PointerPhase::Down => PointerButton::Secondary,
			None => PointerButton::Primary,
		};
		let mut point = info.ptPixelLocation;

		// SAFETY: 書き込み先は有効な POINT である。
		let _ = unsafe { ScreenToClient(self.handle.get(), &mut point) };
		let (x, y) = self.logical(point);
		let event = PointerEvent {
			id: CONTACT | u64::from(id),
			kind,
			phase,
			x,
			y,
			button,
			modifiers: modifiers(),
			pen: Default::default(),
		};

		if phase == PointerPhase::Down {
			self.commit_composing();
			self.take_focus();
		}

		self.remember(id, event);
		self.drive(|host| host.engine.handle(Event::Pointer(event)));
		Some(LRESULT(0))
	}

	/// 触れている点を覚え、離れた点を忘れる。
	fn remember(&self, id: u32, event: PointerEvent) {
		let mut contacts = self.contacts.borrow_mut();
		let was_held = contacts.iter().any(|contact| contact.id == id);

		contacts.retain(|contact| contact.id != id);

		// 触れずに近づけただけのペンは、覚えない。
		if event.phase == PointerPhase::Down || (event.phase == PointerPhase::Move && was_held) {
			contacts.push(Contact { id, event });
		}
	}

	/// 触れている途中で、OS に点を取られた。
	fn cancel_contact(&self, id: u32) {
		let lost = {
			let mut contacts = self.contacts.borrow_mut();
			let index = contacts.iter().position(|contact| contact.id == id);

			index.map(|index| contacts.remove(index))
		};

		if let Some(contact) = lost {
			let event = PointerEvent {
				phase: PointerPhase::Cancel,
				modifiers: Modifiers::default(),
				..contact.event
			};

			self.drive(|host| host.engine.handle(Event::Pointer(event)));
		}
	}
}
