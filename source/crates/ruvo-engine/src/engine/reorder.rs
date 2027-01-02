//! 並べ替えた行の遷移を、確定直前の見た目と再配置後の座標でつなぐ。

use std::rc::Rc;

use ruvo_platform::{JsEngine, NodeId, Platform, Point, TextSystem, Time};

use super::{Engine, Restyler};
use crate::css::style::Style;
use crate::hit::screen_rect;
use crate::input::is_laid_out;
use crate::tree::Tree;

/// 指で並べ替える行は画面、仮想一覧の行は一覧の内側を基準にする。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
	ScreenY,
	ListX,
	ListY,
}

/// 再配置の間だけ表示中の変形を保持する。
pub(super) struct Row {
	id: NodeId,
	start: f32,
	axis: Axis,
	shown: Rc<Style>,
}

/// 仮想一覧では親の内側の位置だけを使い、一覧自体の移動や外側のスクロールを含めない。
fn position(tree: &Tree, id: NodeId, axis: Axis) -> f32 {
	if axis == Axis::ScreenY {
		return screen_rect(tree, id).y;
	}
	let row = &tree.nodes[&id];
	let offset = row
		.parent
		.and_then(|parent| tree.get(parent))
		.map(|parent| parent.layout.offset())
		.unwrap_or_default();
	let rect = row.layout.rect;
	if axis == Axis::ListX {
		rect.x - offset.x
	} else {
		rect.y - offset.y
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 親のスクロールと、隣の行がまだ移動中ならその時点の移動量も含める。
	pub(super) fn reorder_positions(&self, rows: &[NodeId]) -> (Vec<Row>, Vec<Row>) {
		if self.viewport.reduced_motion || rows.is_empty() {
			return (Vec::new(), Vec::new());
		}

		let mut positions = Vec::new();
		let mut list_rows = Vec::new();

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

			let (target, axis) = if node.is_layout_row() {
				let Some(parent) = node.parent.and_then(|parent| self.tree.get(parent)) else {
					continue;
				};
				let axis = if parent.style.layout.is_row() {
					Axis::ListX
				} else {
					Axis::ListY
				};
				(&mut list_rows, axis)
			} else {
				(&mut positions, Axis::ScreenY)
			};
			target.push(Row {
				id,
				start: position(&self.tree, id, axis),
				axis,
				shown: node.style.clone(),
			});
		}

		(positions, list_rows)
	}

	/// 配置だけで動いた分を引き、残った距離を各行の CSS の指定で動かす。
	pub(super) fn settle_rows(&mut self, positions: Vec<Row>, now: Time) {
		for Row {
			id,
			start,
			axis,
			shown,
		} in positions
		{
			if !is_laid_out(&self.tree, id) {
				continue;
			}

			let delta = start - position(&self.tree, id, axis);
			if axis != Axis::ScreenY && delta == 0.0 {
				continue;
			}
			let offset = if axis == Axis::ListX {
				Point { x: delta, y: 0.0 }
			} else {
				Point { x: 0.0, y: delta }
			};
			let mut changes = self.tree.motion_events.changes(id);
			let node = self.tree.nodes.get_mut(&id).expect("表示中の行");

			if !node
				.motion
				.settle_row(&node.base, &shown, offset, now, &mut changes)
			{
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
