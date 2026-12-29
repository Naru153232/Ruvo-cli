//! 押下とホバーの表示、および出入りの通知。

use super::pointer_payload;
use crate::engine::Engine;
use crate::hit::hit_front;
use crate::selection::can_start_selection;
use ruvo_platform::{
	Cursor, JsEngine, NodeId, Platform, PointerButton, PointerEvent, PointerKind, PointerPhase,
	TextSystem,
};

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 対象の指だけを更新する。ほかの指が同じ要素を押していれば表示が変わらない。
	pub(super) fn set_active(&mut self, event: &PointerEvent, id: Option<NodeId>) {
		let active = &mut self.tree.interaction.active;
		let old = match id {
			Some(id) => active.insert(event.id, id),
			None => active.remove(&event.id),
		};

		self.mark_changed_state(old, id);

		if let Some(old) = old.filter(|_| self.tree.hears_press) {
			let payload = pointer_payload(&self.tree, old, event);

			self.emit(old, "pressout", payload);
		}
	}

	/// マウスの下の要素を調べ直し、ホバーとカーソルを変える。
	pub(super) fn update_hover(&mut self) {
		let found = (self.input.mouse).and_then(|point| hit_front(&self.tree, point));
		let id = found.as_ref().map(|hit| hit.id);
		let is_text =
			(found.and_then(|hit| hit.text)).is_some_and(|at| can_start_selection(&self.tree, at));
		let old = std::mem::replace(&mut self.tree.interaction.hover, id);

		self.mark_changed_state(old, id);
		self.report_hover(old, id);
		// 通知を受けたアプリが、消していることがある。
		let id = id.filter(|id| self.tree.get(*id).is_some());
		let cursor = id.and_then(|id| self.tree.nodes[&id].style.text.cursor);
		let cursor = cursor.unwrap_or(match is_text {
			true => Cursor::Text,
			false => Cursor::Default,
		});

		if cursor != self.input.cursor {
			self.input.cursor = cursor;
			self.platform.set_cursor(cursor);
		}
	}

	/// マウスが出入りした要素のうち、通知を求めたものへ伝える。
	fn report_hover(&mut self, old: Option<NodeId>, new: Option<NodeId>) {
		if old == new {
			return;
		}

		let path = |id: Option<NodeId>| -> Vec<NodeId> {
			id.map_or(Vec::new(), |id| self.tree.path(id).collect())
		};
		let (before, after) = (path(old), path(new));
		let hears = |id: &NodeId, names: [&str; 2]| {
			let element = self.tree.nodes[id].element();

			element.is_some_and(|element| names.iter().any(|name| element.flag(name)))
		};
		let left = (before.iter())
			.filter(|id| !after.contains(id) && hears(id, ["onPointerLeave", "onHoverOut"]))
			.map(|id| (*id, "pointerleave"));
		// 外側の要素から順に入る。
		let entered = (after.iter().rev())
			.filter(|id| !before.contains(id) && hears(id, ["onPointerEnter", "onHoverIn"]))
			.map(|id| (*id, "pointerenter"));
		let events: Vec<_> = left.chain(entered).collect();
		let at = self.input.mouse.unwrap_or_default();

		for (id, kind) in events {
			if self.tree.get(id).is_none() {
				continue;
			}

			let event = PointerEvent {
				id: 0,
				phase: PointerPhase::Move,
				kind: PointerKind::Mouse,
				button: PointerButton::Primary,
				x: at.x,
				y: at.y,
				modifiers: Default::default(),
				pen: Default::default(),
			};
			let payload = pointer_payload(&self.tree, id, &event);

			self.emit(id, kind, payload);
		}
	}

	/// 状態が変わった要素のスタイルに印を付ける。両方の祖先に含まれる要素は変わらない。
	pub(crate) fn mark_changed_state(&mut self, old: Option<NodeId>, new: Option<NodeId>) {
		if old == new {
			return;
		}

		let path = |id: Option<NodeId>| -> Vec<NodeId> {
			id.map_or(Vec::new(), |id| self.tree.path(id).collect())
		};
		let (a, b) = (path(old), path(new));
		let top = |from: &[NodeId], other: &[NodeId]| {
			from.iter()
				.take_while(|id| !other.contains(id))
				.last()
				.copied()
		};
		let changed = [top(&a, &b), top(&b, &a)];

		// 子が入れ替わらなくても、`old` と `new` 自身は変わりうる。
		for id in changed.into_iter().chain([old, new]).flatten() {
			self.tree.mark_restyle(id);
		}
	}
}
