//! 並べ替えた行の遷移を、確定直前の見た目と再配置後の座標でつなぐ。

use std::rc::Rc;

use ruvo_platform::{JsEngine, NodeId, Platform, TextSystem, Time};

use super::{Engine, Restyler};
use crate::css::style::Style;
use crate::hit::screen_rect;
use crate::input::is_laid_out;

/// 再配置の間だけ表示中の変形を保持する。
pub(super) struct Row {
	id: NodeId,
	top: f32,
	shown: Rc<Style>,
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 親のスクロールと、隣の行がまだ移動中ならその時点の移動量も含める。
	pub(super) fn reorder_positions(&self, rows: &[NodeId]) -> Vec<Row> {
		if self.viewport.reduced_motion || rows.is_empty() {
			return Vec::new();
		}

		let mut positions = Vec::with_capacity(rows.len());

		for &id in rows {
			if !is_laid_out(&self.tree, id) {
				continue;
			}

			let node = &self.tree.nodes[&id];
			// 仮想一覧の入れ物に付いた印は、先頭の行を追う補正だけに使う。
			if !node.styled
				|| node
					.element()
					.is_some_and(|e| e.props.contains_key("data-ruvo-anchor"))
			{
				continue;
			}

			positions.push(Row {
				id,
				top: screen_rect(&self.tree, id).y,
				shown: node.style.clone(),
			});
		}

		positions
	}

	/// 配置だけで動いた分を引き、残った距離を各行の CSS の指定で動かす。
	pub(super) fn settle_rows(&mut self, positions: Vec<Row>, now: Time) {
		for Row { id, top, shown } in positions {
			if !is_laid_out(&self.tree, id) {
				continue;
			}

			let offset = top - screen_rect(&self.tree, id).y;
			let mut changes = self.tree.motion_events.changes(id);
			let node = self.tree.nodes.get_mut(&id).expect("表示中の行");

			if !node.motion.settle_y(&node.base, &shown, offset, now, &mut changes) {
				continue;
			}

			let (shown, next) = node.motion.sample(&node.base, now, &mut changes);

			self.tree.motion_events.queue(id, changes);
			self.tree.schedule_motion(id, next);

			Restyler {
				tree: &mut self.tree,
				styles: &self.styles,
				viewport: &self.viewport,
				now,
			}
			.show(id, shown);
		}
	}
}
