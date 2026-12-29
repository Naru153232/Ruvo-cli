//! キーボードと支援技術による要素の操作。

use super::{input_available, is_disabled, is_focusable, is_key_pressable, point_payload};
use crate::css::style::Display;
use crate::engine::Engine;
use crate::hit::screen_rect;
use crate::script::Response;
use crate::semantics::role_of;
use ruvo_platform::{JsEngine, KeyEvent, NodeId, Platform, Point, Role, TextSystem};
use serde_json::json;

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// キーボードと支援技術からのボタン操作には現在の表示領域の中心を渡す。
	pub(crate) fn press_button(&mut self, id: NodeId) {
		if self.tree.get(id).is_none_or(|node| !is_key_pressable(node))
			|| is_disabled(&self.tree, id)
		{
			return;
		}

		let rect = screen_rect(&self.tree, id);
		let center = Point {
			x: rect.x + rect.width / 2.0,
			y: rect.y + rect.height / 2.0,
		};

		self.emit(id, "click", point_payload(center));
	}

	/// キーを処理する。文字の編集はしない。使ったかを返す。
	pub(crate) fn key(&mut self, event: &KeyEvent) -> bool {
		self.refresh_input_focus();
		let mut target = self.tree.interaction.focus.or(self.tree.root);

		// 閉じる操作は、フォーカスが外にあっても一番手前の画面や重ねた部品へ届ける。
		if matches!(&*event.key, "Escape" | "GoBack")
			&& let Some(top) = self.back_target()
			&& !target.is_some_and(|id| self.tree.path(id).any(|node| node == top))
		{
			target = Some(top);
		}

		let payload = json!({
			"key": event.key,
			"code": event.code,
			"repeat": event.repeat,
			"shiftKey": event.modifiers.shift,
			"ctrlKey": event.modifiers.ctrl,
			"altKey": event.modifiers.alt,
			"metaKey": event.modifiers.meta,
		});
		let kind = if event.down { "keydown" } else { "keyup" };
		let id = target.unwrap_or(0);

		if self.emit(id, kind, payload) {
			return true;
		}

		// キー処理中の画面切り替えで、隠れたボタンに既定のクリックを送らない。
		self.refresh_input_focus();
		let focus = self.tree.interaction.focus;
		let is_button = focus.is_some_and(|id| {
			is_key_pressable(&self.tree.nodes[&id]) && !is_disabled(&self.tree, id)
		});

		if event.down && self.focus_named(event) {
			return true;
		}

		match &*event.key {
			"Tab" if event.down => self.move_focus(event.modifiers.shift),
			"ContextMenu" if event.down => self.open_menu_by_key(focus),
			"F10" if event.down && event.modifiers.shift => self.open_menu_by_key(focus),
			"Escape" if event.down && focus.is_some() => {
				self.focus(None, false);
				true
			}
			"Enter" if event.down && self.submit_input(event.repeat) => true,
			"Enter" | " " if is_button => {
				let id = focus.expect("確認済み");
				// DOMと同じく、Enterは押したとき、空白は離したときにクリックする。
				let clicks = (event.key == "Enter") == event.down && !event.repeat;

				if clicks {
					self.press_button(id);
				}

				true
			}
			"ArrowLeft" | "ArrowUp" | "ArrowRight" | "ArrowDown" | "Home" | "End"
				if event.down && self.move_in_group(&event.key) =>
			{
				true
			}
			_ => self.scroll_key(event),
		}
	}

	/// `nextFocusDown` などで指定した要素へフォーカスを移す。移せたかを返す。
	fn focus_named(&mut self, event: &KeyEvent) -> bool {
		let name = match &*event.key {
			"ArrowDown" => "nextFocusDown",
			"ArrowUp" => "nextFocusUp",
			"ArrowLeft" => "nextFocusLeft",
			"ArrowRight" => "nextFocusRight",
			"Tab" if !event.modifiers.shift => "nextFocusForward",
			_ => return false,
		};
		let focus = self.tree.interaction.focus;
		let target = focus
			.and_then(|id| self.tree.nodes[&id].element()?.text(name))
			.and_then(|name| self.tree.find_id(name))
			.filter(|id| is_focusable(&self.tree, *id) && input_available(&self.tree, *id));

		if let Some(target) = target {
			self.focus(Some(target), true);
			self.select_all_text(target);
		}

		target.is_some()
	}

	/// タブとラジオボタンは、WAI-ARIA と同じく矢印キーで隣を選ぶ。範囲は `tablist` か
	/// `radiogroup` の役割を持つ祖先で、なければ親の中。移せたかを返す。
	fn move_in_group(&mut self, key: &str) -> bool {
		let Some(focus) = self.tree.interaction.focus else {
			return false;
		};
		let role = |id: NodeId| self.tree.nodes[&id].element().and_then(role_of);
		let Some(kind @ (Role::Tab | Role::Radio)) = role(focus) else {
			return false;
		};
		let is_group = |id: &NodeId| {
			let element = self.tree.nodes[id].element();

			element.is_some_and(|e| matches!(e.text("role"), Some("tablist" | "radiogroup")))
		};
		let Some(group) = (self.tree.path(focus).skip(1).find(is_group))
			.or_else(|| self.tree.nodes[&focus].parent)
		else {
			return false;
		};
		let mut order = Vec::new();
		let mut stack = vec![group];

		while let Some(id) = stack.pop() {
			let node = &self.tree.nodes[&id];

			if node.style.layout.display == Display::None || node.is_disabled() {
				continue;
			}

			if role(id) == Some(kind) && !node.style.text.hidden {
				order.push(id);
			}

			stack.extend(node.children.iter().rev());
		}

		let Some(at) = order.iter().position(|id| *id == focus) else {
			return false;
		};
		let next = match key {
			"Home" => 0,
			"End" => order.len() - 1,
			"ArrowLeft" | "ArrowUp" => (at + order.len() - 1) % order.len(),
			_ => (at + 1) % order.len(),
		};
		let id = order[next];

		if id != focus {
			self.focus(Some(id), true);
			// フォーカスの通知中にアプリが画面を切り替えることがある。
			self.refresh_input_focus();

			if self.tree.interaction.focus == Some(id) {
				self.press_button(id);
			}
		}

		true
	}

	/// フォーカスした要素の中央で、メニューを開く操作を伝える。
	fn open_menu_by_key(&mut self, focus: Option<NodeId>) -> bool {
		let Some(target) = focus.or(self.tree.root) else {
			return false;
		};
		let rect = screen_rect(&self.tree, target);

		let center = Point {
			x: rect.x + rect.width / 2.0,
			y: rect.y + rect.height / 2.0,
		};

		self.open_menu(target, center) == Response::Prevented
	}

	/// 次か前の要素へフォーカスを移す。移せる要素があったかを返す。
	///
	/// OS の操作部品から出た直後は、その部品から進む。部品の中の、隠れた要素には移らない。
	fn move_focus(&mut self, backward: bool) -> bool {
		let focus = self.tree.interaction.focus;
		let left = (self.input.left_control).filter(|_| focus.is_none());
		let mut order = Vec::new();
		// 今いる要素より前にある、移れる要素の数。
		let mut before = None;
		// 重ねた部品があれば、その中だけを回る。
		let start = crate::modal::top_modal(&self.tree).or(self.tree.root);
		let mut stack: Vec<NodeId> = start.into_iter().collect();

		while let Some(id) = stack.pop() {
			let node = &self.tree.nodes[&id];

			if Some(id) == focus.or(left) {
				before = Some(order.len());
			}

			if node.style.layout.display == Display::None || node.is_disabled() {
				continue;
			}

			if is_focusable(&self.tree, id) && !node.style.text.hidden {
				order.push(id);
			}

			stack.extend(node.children.iter().rev());
		}

		// 端まで行ったら反対の端に戻る。
		let next = if backward {
			let at = before.and_then(|before: usize| before.checked_sub(1));

			at.and_then(|at| order.get(at)).or(order.last())
		} else {
			let after = before.unwrap_or(0);
			let is_here = |id: &&NodeId| {
				Some(**id) == focus
					|| left.is_some_and(|left| self.tree.path(**id).any(|id| id == left))
			};
			let here = order[after..].iter().take_while(is_here).count();

			order.get(after + here).or(order.first())
		};
		let Some(id) = next.copied() else {
			return false;
		};

		self.focus(Some(id), true);
		self.select_all_text(id);
		true
	}
}
