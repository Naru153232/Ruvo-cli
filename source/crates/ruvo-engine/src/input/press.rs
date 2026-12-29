//! ポインターの押し始め、選択とメニューの開始。

use super::{
	DOUBLE_CLICK, LONG_PRESS, Press, Selecting, focus_target, input_available, is_disabled,
	point_payload, pointer_payload,
};
use crate::containing::scrollers;
use crate::engine::Engine;
use crate::hit::hit;
use crate::script::Response;
use ruvo_platform::{
	JsEngine, NodeId, Platform, Point, PointerButton, PointerEvent, PointerKind, TextSystem, Time,
};

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 押し始めを処理する。`behind` なら、押した位置にある OS の操作部品より外側の要素を対象に
	/// し、押す操作にはしない。
	pub(super) fn pointer_down(&mut self, event: PointerEvent, point: Point, behind: bool) -> bool {
		let now = self.platform.now();

		// ホストが終了を通知する前に番号を再利用しても、前の要素に押下状態を残さない。
		if let Some(previous) = self.input.presses.get(&event.id) {
			self.pointer_cancel(previous.last);
		}

		// 要素のない所を押したときに、前の結果を残さない。
		self.input.menu_used = false;
		self.input.left_control = None;
		self.update_layout(now);
		let moving = self.moving_scrollers();

		if let Some(target) = hit(&self.tree, point) {
			self.stop_scroll_over(target);
		}

		// 止めた通知で、アプリが要素を消すことがある。
		let target = match behind {
			true => self.behind_control(point).map(|(_, target)| target),
			false => hit(&self.tree, point),
		};
		let Some(target) = target else {
			return false;
		};

		self.hold_pull(target);
		let enabled = !is_disabled(&self.tree, target);
		let primary = event.button == PointerButton::Primary;
		// 動いている一覧に指で触れたら、止めるだけで押す操作にしない。一覧の外は普段どおり押せる。
		let stops = event.kind == PointerKind::Touch
			&& scrollers(&self.tree, target).any(|id| moving.contains(&id));
		let pressable = primary && enabled && !stops && !behind;

		// 指ではスクロールかもしれないので、離すまで選択を残す。
		if event.kind != PointerKind::Touch && primary {
			self.clear_selection();
		}

		let press = Press {
			target,
			start: point,
			last: event,
			last_time: now,
			clicks: pressable,
			long_press: pressable
				.then(|| now + self.tree.long_press_delay(target).unwrap_or(LONG_PRESS)),
			scrolls: None,
			velocity: Point::default(),
			selecting: None,
			claimed: false,
			held: false,
		};

		self.input.presses.insert(event.id, press);
		self.set_active(&event, pressable.then_some(target));

		// 指ではスクロールかもしれないので、離すまでフォーカスを動かさない。
		if event.kind != PointerKind::Touch && primary && enabled {
			self.focus(focus_target(&self.tree, target), false);
			self.press_text(event.id, target, point, now);
		}

		if enabled {
			let payload = pointer_payload(&self.tree, target, &event);
			let held = self.emit(target, "pointerdown", payload);

			if let Some(press) = self.input.presses.get_mut(&event.id) {
				press.held = held;
			}
		}

		if pressable && self.tree.hears_press && self.tree.get(target).is_some() {
			let payload = pointer_payload(&self.tree, target, &event);

			self.emit(target, "pressin", payload);
		}

		if event.button == PointerButton::Secondary {
			self.open_menu(target, point);
		}

		if event.kind == PointerKind::Touch {
			self.start_touch_gesture();
		}

		true
	}

	/// メニューを開く操作を伝え、アプリの反応を返す。
	pub(super) fn open_menu(&mut self, target: NodeId, point: Point) -> Response {
		self.refresh_input_focus();

		let response = match input_available(&self.tree, target) {
			true => self.deliver(target, "contextmenu", point_payload(point)),
			false => Response::Ignored,
		};

		self.input.menu_used = response == Response::Prevented;
		response
	}

	/// 最後の右クリックで、アプリがメニューを開いたかを返す。OSの標準のメニューを出すかの判断に使う。
	pub fn context_menu_used(&self) -> bool {
		self.input.menu_used
	}

	/// マウスで文字を押したときに、キャレットを置くか、選択を始めるか、単語を選ぶ。
	fn press_text(&mut self, pointer: u64, target: NodeId, point: Point, now: Time) {
		let double =
			(self.input.last_click).is_some_and(|(id, at)| id == target && now - at < DOUBLE_CLICK);

		if self.tree.interaction.focus != Some(target) || !self.tree.nodes[&target].is_text_field()
		{
			if self.start_selection(point, double)
				&& !double
				&& let Some(press) = self.input.presses.get_mut(&pointer)
			{
				press.selecting = Some(Selecting::Text);
			}

			return;
		}

		self.place_caret(target, point, false);

		if double {
			self.select_word(target);
		} else if let Some(press) = self.input.presses.get_mut(&pointer) {
			press.selecting = Some(Selecting::Input(target));
		}
	}
}
