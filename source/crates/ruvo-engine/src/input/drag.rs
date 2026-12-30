//! ポインターの移動とスクロールへの切り替え。

use super::{Selecting, TOUCH_SLOP, is_disabled, pointer_payload};
use crate::engine::Engine;
use crate::hit::hit;
use crate::scroll::{Drag, dismisses_keyboard};
use crate::semantics::has_role;
use ruvo_platform::{
	JsEngine, NodeId, Platform, Point, PointerEvent, PointerKind, Role, TextSystem,
};

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 動きを処理する。
	pub(super) fn pointer_move(&mut self, event: PointerEvent, point: Point) -> bool {
		if self.move_touch_gesture(&event) {
			return true;
		}

		let now = self.platform.now();
		let Some(press) = self.input.presses.get_mut(&event.id) else {
			let target = hit(&self.tree, point);

			return match target {
				Some(target) if !is_disabled(&self.tree, target) => {
					self.emit(
						target,
						"pointermove",
						pointer_payload(&self.tree, target, &event),
					);
					true
				}
				target => target.is_some(),
			};
		};
		let (target, selecting) = (press.target, press.selecting);
		let delta = Point {
			x: press.last.x - point.x,
			y: press.last.y - point.y,
		};
		let travel = Point {
			x: press.start.x - point.x,
			y: press.start.y - point.y,
		};
		let distance = travel.x.hypot(travel.y);

		if distance > TOUCH_SLOP {
			press.long_press = None;
		}

		let is_touch = event.kind == PointerKind::Touch;
		let starts = is_touch
			&& press.scrolls.is_none()
			&& selecting.is_none()
			&& !press.held
			&& distance > TOUCH_SLOP;

		// 回す一覧のように余りを渡さない要素の上では、外側の部品に指を渡さない。
		let holds = starts && self.holds_scroll(target, travel);

		if holds && let Some(press) = self.input.presses.get_mut(&event.id) {
			(press.clicks, press.long_press) = (false, None);
		}

		// スクロールより先に、受け持つ要素があるかを尋ねる。
		let offered = starts && !holds && self.tree.has_responders;

		if offered && self.offer_move(&event, target) {
			return true;
		}

		// スライダーの上のドラッグは、値の変更に使う。
		let slides =
			(self.tree.get(target)).is_some_and(|node| has_role(node, |role| role == Role::Slider));

		let drag = (starts && !slides)
			.then(|| self.scroll_start(target, travel))
			.flatten();

		if let Some(drag) = drag {
			self.start_scroll(&event, drag);
		}

		let Some(press) = self.input.presses.get_mut(&event.id) else {
			return true;
		};

		if let Some(drag) = press.scrolls {
			let delta = drag.axis.mask(delta);
			let elapsed = (now - press.last_time).max(1.0) as f32;
			// 直前までの速さと混ぜて、細かい揺れをならす。
			let mix = |old: f32, delta: f32| old * 0.4 + delta / elapsed * 0.6;

			press.velocity = Point {
				x: mix(press.velocity.x, delta.x),
				y: mix(press.velocity.y, delta.y),
			};
			(press.last, press.last_time) = (event, now);
			// 同じ要素を何本の指で動かしても、指の動いた分だけ進める。
			let fingers = self.dragging_fingers(drag.target).max(1) as f32;
			let delta = Point {
				x: delta.x / fingers,
				y: delta.y / fingers,
			};

			self.drag_scroll(drag.target, delta);
			return true;
		}

		press.last = event;

		if press.claimed {
			return true;
		}

		match selecting {
			// 長押しで選んだ単語が、指の小さな揺れで縮まないようにする。
			Some(Selecting::Input(input)) if !is_touch || distance > TOUCH_SLOP => {
				self.place_caret(input, point, true);
			}
			Some(Selecting::Text) if !is_touch || distance > TOUCH_SLOP => {
				self.extend_selection(point);
			}
			_ => {}
		}

		if self.input.auto_scroll.is_none() && self.next_auto_scroll().is_some() {
			self.input.auto_scroll = Some(now);
		}

		if !offered && !holds {
			self.offer_move(&event, target);
		}

		true
	}

	/// 動きを伝える。アプリの要素が操作を受け持ったら、押す操作とスクロールを止めて `true` を返す。
	fn offer_move(&mut self, event: &PointerEvent, target: NodeId) -> bool {
		if self.tree.get(target).is_none() || is_disabled(&self.tree, target) {
			return false;
		}

		let payload = pointer_payload(&self.tree, target, event);

		if !self.emit(target, "pointermove", payload) {
			return false;
		}

		let Some(press) = self.input.presses.get_mut(&event.id) else {
			return true;
		};

		press.last = *event;

		// 触れた時点で受け持っていた要素は、動かしても押す操作を続ける。
		if !press.held && self.tree.has_responders {
			(press.held, press.clicks, press.long_press) = (true, false, None);
			self.set_active(event, None);
		}

		true
	}

	/// この要素をスクロールしている指の数を返す。
	pub(crate) fn dragging_fingers(&self, target: NodeId) -> usize {
		(self.input.presses.values())
			.filter(|press| press.scrolls.is_some_and(|drag| drag.target == target))
			.count()
	}

	/// 押す操作を取り消し、スクロールに切り替える。
	fn start_scroll(&mut self, event: &PointerEvent, drag: Drag) {
		// ほかの指が既に動かしていれば、始まりは伝えてある。
		let begins = self.dragging_fingers(drag.target) == 0;
		let Some(press) = self.input.presses.get_mut(&event.id) else {
			return;
		};

		(press.scrolls, press.clicks, press.long_press) = (Some(drag), false, None);
		let target = press.target;

		let claimed = press.claimed;

		self.set_active(event, None);
		self.take_over(drag.target);

		// 中身を動かし始めたら、指定した一覧ではキーボードを閉じる。
		let dismisses = self
			.tree
			.path(drag.target)
			.any(|id| dismisses_keyboard(&self.tree, id));

		if dismisses && self.focused_input().is_some() {
			self.focus(None, false);
		}

		if begins {
			self.emit_position(drag.target, "scrollbegindrag");
		}

		if claimed {
			return;
		}

		self.emit(
			target,
			"pointercancel",
			pointer_payload(&self.tree, target, event),
		);
	}
}
