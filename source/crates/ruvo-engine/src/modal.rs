//! 重ねた部品 (`data-ruvo-modal`) の中にフォーカスと読み上げを閉じ込める。
//!
//! 主な機能
//! - 一番手前の重ねた部品を調べる
//! - 開いたら後ろのフォーカスを外し、閉じたら元に戻す

use ruvo_platform::{JsEngine, NodeId, Platform, TextSystem};

use crate::css::style::Display;
use crate::engine::Engine;
use crate::input::{focus_target, input_available};
use crate::tree::Tree;

/// 表示している中で、一番手前の重ねた部品を返す。表示の順で後ろの要素ほど手前とする。
pub(crate) fn top_modal(tree: &Tree) -> Option<NodeId> {
	if tree.modals.is_empty() {
		return None;
	}

	let mut found = None;
	let mut stack: Vec<NodeId> = tree.root.into_iter().collect();

	while let Some(id) = stack.pop() {
		let node = &tree.nodes[&id];

		if node.style.layout.display == Display::None {
			continue;
		}

		if tree.modals.contains(&id) {
			found = Some(id);
		}

		stack.extend(node.children.iter().rev());
	}

	found
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 重ねた部品が変わったときに、フォーカスを外すか戻す。配置を決めた後に呼ぶ。
	pub(crate) fn sync_modal(&mut self) {
		let top = top_modal(&self.tree);

		if self.modal_stack.last().map(|(id, _)| *id) == top {
			return;
		}

		let mut restore = None;

		// 閉じた部品を手前から外し、開く前のフォーカスを思い出す。
		while let Some(&(id, saved)) = self.modal_stack.last() {
			if Some(id) == top || (self.tree.modals.contains(&id) && self.tree.is_shown(id)) {
				break;
			}

			self.modal_stack.pop();
			restore = saved;
		}

		let focus = self.tree.interaction.focus;

		if let Some(top) = top
			&& !self.modal_stack.iter().any(|(id, _)| *id == top)
		{
			self.modal_stack.push((top, focus.or(restore)));

			if focus.is_some_and(|focus| !self.tree.path(focus).any(|id| id == top)) {
				self.focus(None, false);
			}
		} else if let Some(saved) = restore
			&& focus.is_none_or(|focus| !self.tree.is_shown(focus))
			&& self.tree.get(saved).is_some()
			&& input_available(&self.tree, saved)
			&& focus_target(&self.tree, saved) == Some(saved)
		{
			// 標準シートの親へ戻る場合は、同じ欄の値と選択、表示位置をそのまま使う。
			if let Some(parent) = top
				&& self.tree.nodes[&parent]
					.element()
					.is_some_and(|el| el.flag("data-native-sheet"))
			{
				if self.tree.path(saved).any(|id| id == parent) {
					self.resume_focus(saved);
				}
			} else {
				self.focus(Some(saved), false);
			}
		}
	}
}
