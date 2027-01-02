//! マウスとキーボードのイベントを Engine に渡す。
//!
//! 主な機能
//! - マウスの位置、ボタン、スクロールの受け渡し
//! - 物理キーと、AppKit の編集の仕組みへの振り分け

use objc2::{DefinedClass, Message};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventPhase, NSEventSubtype, NSEventType};
use objc2_foundation::{NSArray, NSPointInRect};
use ruvo_platform::{
	Event, GestureEvent, GesturePhase, KeyEvent, Modifiers, PenInput, PointerEvent, PointerKind,
	PointerPhase, WheelEvent, WheelPhase,
};
use ruvo_shell_macos::mouse::wheel_delta;

use super::view::HostView;

/// マウスの pointerId。マウスは常に1つの点として扱う。
const MOUSE: u64 = 1;

impl HostView {
	/// ボタンを押したことを伝える。
	pub fn press(&self, event: &NSEvent) {
		let control = modifiers(event).ctrl;
		let button = self
			.ivars()
			.buttons
			.borrow_mut()
			.press(event.buttonNumber(), control);

		if button.is_some() {
			// 変換中に別の場所を押したら、macOS の入力欄と同じく、その時点の文字で確定する。
			self.commit_marked_text();
			self.pointer(event, PointerPhase::Down);
		}
	}

	/// ボタンを離したことを伝える。
	pub fn release(&self, event: &NSEvent) {
		let held = self.ivars().buttons.borrow().current();
		let released = self
			.ivars()
			.buttons
			.borrow_mut()
			.release(event.buttonNumber());

		if released.is_none() {
			return;
		}

		let pointer = PointerEvent {
			button: held,
			..self.pointer_event(event, PointerPhase::Up)
		};

		self.drive(move |host| host.engine.handle(Event::Pointer(pointer)));
		// 外で離した場合、押している間に見送った「外へ出た」をここで伝える。
		let point = self.convertPoint_fromView(event.locationInWindow(), None);

		if !NSPointInRect(point, self.bounds()) {
			self.pointer(event, PointerPhase::Leave);
		}
	}

	/// 押しているボタンがあれば、OS に取られたものとして取り消し、次のクリックを受け付ける。
	pub fn cancel_press(&self) {
		let cancelled = self.ivars().buttons.borrow_mut().cancel();
		let (Some(button), Some(window)) = (cancelled, self.window()) else {
			return;
		};
		let point = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);

		self.drive(move |host| {
			host.engine.handle(Event::Pointer(PointerEvent {
				id: MOUSE,
				kind: PointerKind::Mouse,
				phase: PointerPhase::Cancel,
				x: point.x as f32,
				y: point.y as f32,
				button,
				modifiers: Modifiers::default(),
				pen: PenInput::default(),
			}))
		});
	}

	/// マウスのイベントを渡す。
	pub fn pointer(&self, event: &NSEvent, phase: PointerPhase) {
		let pointer = self.pointer_event(event, phase);

		self.drive(move |host| host.engine.handle(Event::Pointer(pointer)));
	}

	/// マウスのイベントを Engine の形にする。
	fn pointer_event(&self, event: &NSEvent, phase: PointerPhase) -> PointerEvent {
		let point = self.convertPoint_fromView(event.locationInWindow(), None);
		let pen = pen(event);

		PointerEvent {
			id: MOUSE,
			kind: match pen.is_some() {
				true => PointerKind::Pen,
				false => PointerKind::Mouse,
			},
			phase,
			x: point.x as f32,
			y: point.y as f32,
			button: self.ivars().buttons.borrow().current(),
			modifiers: modifiers(event),
			pen: pen.unwrap_or_default(),
		}
	}

	/// トラックパッドの拡大と回転を渡す。
	pub fn gesture(&self, event: &NSEvent, scale: f32, rotation: f32) {
		let point = self.convertPoint_fromView(event.locationInWindow(), None);
		let phase = event.phase();
		let gesture = GestureEvent {
			phase: match () {
				_ if phase.contains(NSEventPhase::Began) => GesturePhase::Began,
				_ if phase.intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) => {
					GesturePhase::Ended
				}
				_ => GesturePhase::Changed,
			},
			x: point.x as f32,
			y: point.y as f32,
			scale,
			rotation,
		};

		self.drive(move |host| host.engine.handle(Event::Gesture(gesture)));
	}

	/// スクロールを渡す。
	pub fn wheel(&self, event: &NSEvent) {
		let phase = event.phase();
		let ended = NSEventPhase::Ended | NSEventPhase::Cancelled;

		// 段階のないマウスのホイールに、前のトラックパッドの操作の状態を使わない。
		if phase.is_empty() && event.momentumPhase().is_empty() {
			self.wheel_phase(WheelPhase::Ended);
		}

		if phase.contains(NSEventPhase::Began) {
			self.wheel_phase(WheelPhase::Began);
		}

		self.move_wheel(event);

		if phase.intersects(ended) {
			self.wheel_phase(WheelPhase::Released);
		}

		if event.momentumPhase().intersects(ended) {
			self.wheel_phase(WheelPhase::Ended);
		}
	}

	/// トラックパッドの操作の区切りを渡す。
	fn wheel_phase(&self, phase: WheelPhase) {
		self.drive(move |host| host.engine.handle(Event::WheelPhase(phase)));
	}

	/// スクロールの移動量を渡す。
	fn move_wheel(&self, event: &NSEvent) {
		let point = self.convertPoint_fromView(event.locationInWindow(), None);
		let (delta_x, delta_y) = wheel_delta(
			event.scrollingDeltaX(),
			event.scrollingDeltaY(),
			event.hasPreciseScrollingDeltas(),
		);

		// トラックパッドは、指を置いただけでも移動のないイベントを送る。
		if (delta_x, delta_y) == (0.0, 0.0) {
			return;
		}

		let wheel = WheelEvent {
			x: point.x as f32,
			y: point.y as f32,
			delta_x,
			delta_y,
		};

		self.drive(move |host| host.engine.handle(Event::Wheel(wheel)));
	}

	/// Command との組み合わせを、メニューより先に Engine へ渡す。アプリが使ったかを返す。
	pub fn key_equivalent(&self, event: &NSEvent) -> bool {
		if event.r#type() != NSEventType::KeyDown || !modifiers(event).meta || self.is_composing() {
			return false;
		}

		// ほかの処理の途中では、使われたかをその場で答えられない。メニューに任せ、メニューも
		// 使わなければ、keyDown: に届いたところで列に入れる。
		if self.ivars().events.busy() {
			return false;
		}

		// 使われなければ、同じイベントが keyDown: にも届くことがある。
		self.ivars().sent_key.set(event.timestamp());
		let event = event.retain();

		self.in_order(move |view| view.send_key_down(&event)) == Some(true)
	}

	/// 押したキーを、アプリ、IME と編集の順に渡す。
	///
	/// IME は文字の位置や選択範囲をその場で読み返すので、Engine の処理が終わってから渡す。
	/// ほかの処理の途中で届いたキーは、アプリに順番どおりに渡し、IME へは次の番に渡す。
	pub fn press_key(&self, event: &NSEvent) {
		let key = event.retain();

		if self.ivars().events.busy() {
			self.in_order(move |view| {
				if view.offer_key(&key) {
					view.timer(0.0, move |view| view.interpret_key(&key));
				}
			});
		} else if self.in_order(move |view| view.offer_key(&key)) == Some(true) {
			self.interpret_key(event);
		}
	}

	/// 押したキーをアプリに渡し、IME と編集にも渡すかを返す。`in_order` の中だけで呼ぶ。
	fn offer_key(&self, event: &NSEvent) -> bool {
		// 変換中のキーは IME のものである。確定の Enter などをアプリに見せない。
		if !self.is_composing() {
			let sent = self.ivars().sent_key.get() == event.timestamp();

			if !sent && self.send_key_down(event) {
				return false;
			}
		}

		// アプリの処理で編集中の欄が変わることがあるので、ここで調べる。
		self.ivars().input.get().is_some()
	}

	/// キーを IME と、AppKit の編集の割り当てに渡す。
	fn interpret_key(&self, event: &NSEvent) {
		self.interpretKeyEvents(&NSArray::from_slice(&[event]));
	}

	/// 押したキーを Engine に渡し、使われたかを返す。`in_order` の中だけで呼ぶ。
	fn send_key_down(&self, event: &NSEvent) -> bool {
		let modifiers = modifiers(event);
		// Control や Command を押していると、characters は制御文字などになる。
		let characters = if modifiers.shortcut() {
			event.charactersIgnoringModifiers()
		} else {
			event.characters()
		};
		let characters = characters.map(|text| text.to_string()).unwrap_or_default();
		let key = self.ivars().keyboard.borrow_mut().press(
			event.keyCode(),
			&characters,
			event.isARepeat(),
			modifiers,
		);

		self.drive_now(|host| host.engine.handle(Event::Key(key)))
			.unwrap_or(false)
	}

	/// 離したキーを渡す。
	pub fn release_key(&self, event: &NSEvent) {
		let key = self
			.ivars()
			.keyboard
			.borrow_mut()
			.release(event.keyCode(), modifiers(event));

		self.send_keys(key);
	}

	/// 修飾キーの変化を渡す。
	pub fn change_modifier(&self, event: &NSEvent) {
		let keys = self
			.ivars()
			.keyboard
			.borrow_mut()
			.change_modifier(event.keyCode(), modifiers(event));

		self.send_keys(keys);
	}

	/// 押されているキーをすべて離す。
	pub fn release_keys(&self) {
		let keys = self.ivars().keyboard.borrow_mut().release_all();

		self.send_keys(keys);
	}

	/// キーのイベントを順に渡す。
	fn send_keys(&self, keys: impl IntoIterator<Item = KeyEvent> + 'static) {
		self.drive(move |host| {
			for key in keys {
				host.engine.handle(Event::Key(key));
			}
		});
	}
}

/// ペンタブレットの筆圧と傾きを返す。ほかの装置なら `None`。
fn pen(event: &NSEvent) -> Option<PenInput> {
	let is_mouse = matches!(
		event.r#type(),
		NSEventType::LeftMouseDown
			| NSEventType::LeftMouseUp
			| NSEventType::LeftMouseDragged
			| NSEventType::RightMouseDown
			| NSEventType::RightMouseUp
			| NSEventType::RightMouseDragged
			| NSEventType::MouseMoved
	);

	// マウスのボタンと移動以外では、種類の読み取りが例外になることがある。
	if !is_mouse || event.subtype() != NSEventSubtype::TabletPoint {
		return None;
	}

	let tilt = event.tilt();

	Some(PenInput {
		pressure: event.pressure().clamp(0.0, 1.0),
		tilt_x: tilt.x as f32 * 90.0,
		tilt_y: tilt.y as f32 * 90.0,
	})
}

/// 押されている修飾キーを Engine の形にする。
fn modifiers(event: &NSEvent) -> Modifiers {
	let flags = event.modifierFlags();

	Modifiers {
		shift: flags.contains(NSEventModifierFlags::Shift),
		ctrl: flags.contains(NSEventModifierFlags::Control),
		alt: flags.contains(NSEventModifierFlags::Option),
		meta: flags.contains(NSEventModifierFlags::Command),
	}
}
