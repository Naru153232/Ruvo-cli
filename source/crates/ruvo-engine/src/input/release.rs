//! ポインターを離したときの操作と取り消し。

use super::{focus_target, input_available, is_key_pressable, point_payload, pointer_payload};
use crate::engine::Engine;
use crate::hit::{hit, local_point};
use crate::tree::Node;
use ruvo_platform::{JsEngine, NodeId, Platform, Point, PointerEvent, PointerKind, TextSystem};

/// 押している間を知りたい要素かを返す。`Pressable` などが当たる。
fn watches_press(node: &Node) -> bool {
	let listens = |name| node.element().is_some_and(|element| element.flag(name));

	["onPressIn", "onPressOut"].into_iter().any(listens)
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 離したときの処理をする。
	pub(super) fn pointer_up(&mut self, event: PointerEvent, point: Point) -> bool {
		let Some(press) = self.input.presses.remove(&event.id) else {
			return false;
		};

		self.set_active(&event, None);
		self.end_touch_gesture(event.id);
		let now = self.platform.now();

		if let Some(drag) = press.scrolls {
			// 指を止めてから離したら、慣性を付けない。
			let velocity = match now - press.last_time < 60.0 {
				true => press.velocity,
				false => Point::default(),
			};

			self.end_drag(drag, velocity);
			self.settle_loose();
			return true;
		}

		self.release_idle_pull();

		if press.claimed {
			return true;
		}

		self.refresh_input_focus();

		if !input_available(&self.tree, press.target) {
			// 途中で無効や非表示になった要素にも、ドラッグを終えられるよう取り消しを伝える。
			// 画面ごと消えていても、SDK が離していない指を数え続けないように伝える。
			if !press.claimed {
				let payload = pointer_payload(&self.tree, press.target, &event);

				self.emit(press.target, "pointercancel", payload);
			}

			return true;
		}

		self.emit(
			press.target,
			"pointerup",
			pointer_payload(&self.tree, press.target, &event),
		);

		if !press.clicks {
			return true;
		}

		self.refresh_input_focus();

		if !input_available(&self.tree, press.target) {
			return true;
		}

		// 押した要素と離した要素の、共通の祖先がクリックを受ける。
		let released = hit(&self.tree, point);
		let path: Vec<NodeId> = released.map_or(Vec::new(), |id| self.tree.path(id).collect());
		// 指が少しずれて離れても、`pressRetentionOffset` の中なら押した要素のクリックにする。
		let kept = self.tree.path(press.target).find(|id| {
			let Some(sides) = self.tree.nodes[id]
				.touch()
				.and_then(|touch| touch.retention)
			else {
				return false;
			};
			let at = local_point(&self.tree, *id, point);

			at.is_some_and(|at| self.tree.nodes[id].is_within(sides, at))
		});
		let common = self.tree.path(press.target).find(|id| path.contains(id));
		let common = kept.or(common);

		if let Some(target) = common {
			if event.kind == PointerKind::Touch {
				self.clear_selection();
				let focus = focus_target(&self.tree, target);

				self.focus(focus, false);
				self.refresh_input_focus();

				if !input_available(&self.tree, target) {
					return true;
				}

				// フォーカスの通知の中で、アプリが消していることがある。
				if focus == Some(target) && self.tree.get(target).is_some_and(Node::is_text_field) {
					self.place_caret(target, point, false);
				}
			}

			self.input.last_click = Some((target, now));
			self.emit(target, "click", point_payload(point));
		}

		true
	}

	/// 押している要素が消える前に、操作の続きを残る祖先へ移す。
	///
	/// 移さないと、動きも離したことも誰にも届かず、引いて動かす部品が途中で止まったままになる。
	pub(crate) fn keep_presses(&mut self, removed: NodeId) {
		if self.input.presses.is_empty() {
			return;
		}

		let Some(parent) = self.tree.get(removed).and_then(|node| node.parent) else {
			return;
		};
		let tree = &self.tree;
		let inside = |target: NodeId| tree.path(target).any(|id| id == removed);
		let mut moved = Vec::new();

		if let Some(gesture) = &mut self.input.gesture {
			gesture.keep(inside, parent);
		}

		for (pointer, press) in &mut self.input.presses {
			if tree.get(press.target).is_none() || !inside(press.target) {
				continue;
			}

			// 押せる部品か、押している間を知る部品の中身が入れ替わっただけなら、クリックと長押しを続ける。
			let is_part = |id: NodeId| {
				let node = &tree.nodes[&id];

				is_key_pressable(node) || watches_press(node)
			};
			let lost = tree
				.path(press.target)
				.take_while(|id| *id != parent)
				.any(is_part);

			if lost || !tree.path(parent).any(is_part) {
				(press.clicks, press.long_press) = (false, None);
			}

			(press.target, press.selecting) = (parent, None);
			moved.push(*pointer);
		}

		// 押している見た目と、離した通知を、残る祖先に続けさせる。
		for pointer in moved {
			if let Some(active) = self.tree.interaction.active.get_mut(&pointer) {
				*active = parent;
			}
		}
	}

	/// 触れている指がなくなったら、端より先へ引いた分と、途中で止めた動きを戻す。
	fn release_idle_pull(&mut self) {
		if self.input.presses.is_empty() {
			self.release_pull(Point::default());
			self.settle_loose();
		}
	}

	/// システムに取られた操作を終える。
	pub(super) fn pointer_cancel(&mut self, event: PointerEvent) -> bool {
		let Some(press) = self.input.presses.remove(&event.id) else {
			return false;
		};

		self.set_active(&event, None);
		self.end_touch_gesture(event.id);

		if let Some(drag) = press.scrolls {
			self.end_drag(drag, Point::default());
		}

		self.release_idle_pull();

		if press.scrolls.is_none() && !press.claimed {
			let payload = pointer_payload(&self.tree, press.target, &event);

			self.emit(press.target, "pointercancel", payload);
		}

		true
	}
}
