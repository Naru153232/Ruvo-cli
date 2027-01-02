//! 長押しと入力の待ち時間の処理。

use super::{Selecting, input_available, point_payload, position};
use crate::engine::Engine;
use crate::script::Response;
use ruvo_platform::{JsEngine, NodeId, Platform, Point, PointerKind, TextSystem, Time, WheelPhase};

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 時刻になった長押しとキャレットの点滅を処理する。
	pub(crate) fn input_wake(&mut self, now: Time) {
		let mut targets = Vec::new();

		for press in self.input.presses.values_mut() {
			if press.long_press.is_some_and(|at| at <= now) {
				press.long_press = None;
				let pointer = press.last.id;

				targets.push((pointer, press.target, position(&press.last)));
			}
		}

		for (pointer, target, point) in targets {
			// 長押しに使われなければ、ゆっくり押しただけなので、離したときにクリックにする。
			if self.long_press(pointer, target, point)
				&& let Some(press) = self.input.presses.get_mut(&pointer)
			{
				press.clicks = false;
			}
		}

		self.wake_bars(now);
		self.wake_trackpad(now);

		if self.input.caret.blink(now) {
			self.dirty = true;
		}
	}

	/// 長押しを伝え、使われなければメニューと文字の選択を順に試す。どれかに使われたかを返す。
	fn long_press(&mut self, pointer: u64, target: NodeId, point: Point) -> bool {
		self.refresh_input_focus();

		if !input_available(&self.tree, target) {
			return false;
		}

		// 同じ要素に複数の指が触れていても、長押しとその後の移動・解放を結び付けられるようにする。
		let mut payload = point_payload(point);

		payload["pointerId"] = pointer.into();
		let pressed = self.deliver(target, "longpress", payload);

		if pressed == Response::Prevented {
			return true;
		}

		// 指とペンの長押しは、マウスの右クリックと同じ操作として扱う。
		let is_mouse = (self.input.presses.get(&pointer))
			.is_some_and(|press| press.last.kind == PointerKind::Mouse);
		let menu = match is_mouse {
			true => Response::Ignored,
			false => self.open_menu(target, point),
		};

		if menu == Response::Prevented {
			return true;
		}

		let selected = self.select_by_long_press(pointer, point);

		selected || pressed == Response::Heard || menu == Response::Heard
	}

	/// 指の長押しで単語を選ぶ。そのまま動かすと選択を広げる。選択に使ったかを返す。
	fn select_by_long_press(&mut self, pointer: u64, point: Point) -> bool {
		let press = self.input.presses.get(&pointer);
		let is_touch = press.is_some_and(|press| press.last.kind == PointerKind::Touch);
		let target = press.map(|press| press.target);

		if is_touch
			&& let Some(target) = target
			&& self.select_input_word(target, point)
		{
			if self.touched_input() == Some(target)
				&& let Some(press) = self.input.presses.get_mut(&pointer)
			{
				press.selecting = Some(Selecting::Input(target));
			}

			return true;
		}

		if !is_touch || !self.platform.selects_text_by_touch() || !self.start_selection(point, true)
		{
			return false;
		}

		// 入力欄を編集したままだと、コピーの対象が決まらない。
		if self.focused_input().is_some() {
			self.focus(None, false);
		}

		if let Some(press) = self.input.presses.get_mut(&pointer) {
			press.selecting = Some(Selecting::Text);
		}

		true
	}

	/// フォーカスを失ったとき、離した通知の届かない指も番号順に一度だけ取り消す。
	pub(crate) fn cancel_pointers(&mut self) {
		self.stop_scroll();
		let mut last: Vec<_> = self
			.input
			.presses
			.values()
			.map(|press| press.last)
			.collect();

		crate::sort::unstable_by(&mut last, |a, b| a.id.cmp(&b.id));

		for event in last {
			self.pointer_cancel(event);
		}

		// トラックパッドの操作は、終わりの通知が届かないことがある。
		self.wheel_phase(WheelPhase::Ended);
		self.finish_gesture();
	}
}
