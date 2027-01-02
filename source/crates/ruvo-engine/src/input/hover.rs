//! 押下とホバーの表示、および出入りの通知。

use super::pointer_payload;
use crate::css::selector::State;
use crate::engine::Engine;
use crate::hit::hit_front;
use crate::selection::can_start_selection;
use crate::tree::{Reach, Tree};
use ruvo_platform::{
	Cursor, JsEngine, NodeId, Platform, PointerButton, PointerEvent, PointerKind, PointerPhase,
	TextSystem,
};

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 描き足さずにスクロールしたときも、マウスの下を通った行へ出入りを伝える。
	/// 通知によって描画が必要になったときは、読み上げ位置もその描画で合わせる。
	pub fn native_hover_pending(&mut self) -> bool {
		if self.input.mouse.is_some() && self.input.presses.is_empty() && !self.needs_frame() {
			self.update_hover();
			self.settle();
		}

		self.needs_frame()
	}

	/// 対象の指だけを更新する。ほかの指が同じ要素を押していれば表示が変わらない。
	pub(super) fn set_active(&mut self, event: &PointerEvent, id: Option<NodeId>) {
		let active = &mut self.tree.interaction.active;
		let old = match id {
			Some(id) => active.insert(event.id, id),
			None => active.remove(&event.id),
		};

		self.tree.mark_changed_state(old, id, &[State::Active]);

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

		// スクロール中、マウスの下を行が通るたびに不要な描画を予約しない。
		// ホバーの記録、アプリへの出入りの通知、カーソルの変更は常に行う。
		if self
			.tree
			.outer
			.as_ref()
			.is_none_or(|outer| outer.hover.any())
		{
			self.tree.mark_changed_state(old, id, &[State::Hover]);
		}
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
}

impl Tree {
	/// 操作で状態の変わる経路だけを調べる。祖先や兄弟の状態を条件にするルールが
	/// あるときは、その状態の変更が経路の外にも届くようにする。
	pub(crate) fn mark_changed_state(
		&mut self,
		old: Option<NodeId>,
		new: Option<NodeId>,
		states: &[State],
	) {
		if old == new {
			return;
		}

		let path = |id: Option<NodeId>| -> Vec<NodeId> {
			id.map_or(Vec::new(), |id| self.path(id).collect())
		};
		let (mut before, mut after) = (path(old), path(new));
		let focus = states.contains(&State::Focus) || states.contains(&State::FocusVisible);

		// 共通の祖先は :hover、:active、:focus-within が変わらない。
		// 親子間でフォーカスが移るときは、親自身を長いほうの経路に 1 回だけ残す。
		while !before.is_empty() && before.last() == after.last() {
			if focus && before.len() == 1 {
				before.clear();
				break;
			}
			if focus && after.len() == 1 {
				after.clear();
				break;
			}

			before.pop();
			after.pop();
		}

		let local = self.outer.as_ref().is_some_and(|outer| {
			!self.has_containers && states.iter().all(|state| !outer.states.contains(state))
		});

		// 共通部分を外してから絞る。対象の子を押した場合も、対象自身は残る。
		let targets = self.outer.as_ref().and_then(|outer| match states {
			[State::Hover] => Some(&outer.hover),
			[State::Active] => Some(&outer.active),
			_ => None,
		});
		if let Some(targets) = targets {
			for branch in [&mut before, &mut after] {
				branch.retain(|id| {
					self.get(*id)
						.and_then(|node| node.element())
						.is_some_and(|element| targets.includes(&element.tag, &element.classes))
				});
			}
		}

		for branch in [before, after] {
			if local {
				// 継承する値が変われば Restyler が子へ伝える。
				self.restyle
					.extend(branch.into_iter().map(|id| (id, Reach::Own)));
			} else if let Some(&top) = branch.last() {
				self.mark_restyle(top);
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::css::cascade::StyleSet;

	/// 親子・兄弟や関数の中でも、状態と同じ要素のクラスまたはタグだけで絞る。
	#[test]
	fn matches_hover_targets_in_descendant_and_nested_rules() {
		let mut styles = StyleSet::default();
		let warnings = styles.replace(vec![ruvo_protocol::Style {
			id: "app.css".into(),
			css: ".link:hover > text, text:not(.skip:hover), button:hover + .next { color:red }"
				.into(),
		}]);
		let targets = styles.outer_names().hover;

		assert!(warnings.is_empty(), "{warnings:?}");
		assert!(targets.includes("button", &[]));
		assert!(targets.includes("view", &["link".into()]));
		assert!(targets.includes("text", &["skip".into()]));
		assert!(!targets.includes("text", &[]));
		assert!(!targets.includes("view", &["next".into()]));
	}

	/// 自身、祖先、擬似要素と入れ子の条件を含め、シートの差し替えごとに調べ直す。
	#[test]
	fn tracks_hover_in_nested_selectors_and_replaced_sheets() {
		let mut styles = StyleSet::default();

		for selector in [
			"view:hover",
			".a:where(:not(:hover)) + text",
			"text:hover::before",
			"view:active",
		] {
			let warnings = styles.replace(vec![ruvo_protocol::Style {
				id: "app.css".into(),
				css: format!("{selector} {{ color: red }}"),
			}]);

			assert!(warnings.is_empty(), "{warnings:?}");
			assert_eq!(
				styles.outer_names().hover.any(),
				selector.contains(":hover")
			);
		}
	}

	/// 別の状態に兄弟セレクターがあっても、押下のたびに全画面を計算し直さない。
	#[test]
	fn pressing_marks_only_the_path_to_the_button() {
		let mut styles = StyleSet::default();
		let warnings = styles.replace(vec![ruvo_protocol::Style {
			id: "app.css".into(),
			css: ".bar:is(:hover, :focus-within) + view { color: red }
				.bar > button:not(:active) { color: blue }"
				.into(),
		}]);
		let mut tree = Tree::default();

		assert!(warnings.is_empty(), "{warnings:?}");
		tree.create(1, "view");
		tree.set_root(1);
		tree.create(2, "view");
		tree.insert(1, 2, None);
		tree.create(3, "button");
		tree.insert(2, 3, None);
		tree.outer = Some(styles.outer_names());
		tree.depends_on_siblings = styles.depends_on_siblings;

		for (old, new) in [(None, Some(3)), (Some(3), None)] {
			tree.restyle.clear();
			tree.mark_changed_state(old, new, &[State::Active]);
			assert_eq!(
				tree.restyle,
				[(3, Reach::Own), (2, Reach::Own), (1, Reach::Own)]
			);
		}

		tree.restyle.clear();
		tree.mark_changed_state(Some(3), Some(2), &[State::Hover]);
		assert_eq!(tree.restyle, [(2, Reach::Subtree)]);

		for (old, new) in [(Some(2), Some(3)), (Some(3), Some(2))] {
			tree.restyle.clear();
			tree.mark_changed_state(old, new, &[State::Focus, State::FocusWithin]);
			assert_eq!(tree.restyle, [(1, Reach::Subtree)]);
		}
	}

	/// 押す場所に合わせて候補を絞り、祖先へのクラス追加や削除もその場で反映する。
	#[test]
	fn filters_only_the_pressed_path_by_active_rules() {
		let mut styles = StyleSet::default();
		let warnings = styles.replace(vec![ruvo_protocol::Style {
			id: "app.css".into(),
			css: ".tab:active + .note, text:active, view:hover { color: red }".into(),
		}]);
		let mut tree = Tree::default();

		assert!(warnings.is_empty(), "{warnings:?}");
		tree.create(1, "view");
		tree.set_root(1);
		tree.create(2, "view");
		tree.insert(1, 2, None);
		tree.create(3, "button");
		tree.insert(2, 3, None);
		tree.outer = Some(styles.outer_names());
		tree.depends_on_siblings = styles.depends_on_siblings;

		for class in ["", "tab", "other"] {
			tree.set_prop(2, "class", &class.into());
			tree.restyle.clear();
			tree.mark_changed_state(None, Some(3), &[State::Active]);
			if class == "tab" {
				assert_eq!(tree.restyle, [(1, Reach::Subtree)]);
			} else {
				assert!(tree.restyle.is_empty());
			}
		}
	}
}
