//! 行の大きさを SDK に知らせ、先の行の大きさが変わっても見えている位置を保つ。
//!
//! `data-ruvo-measure` を持つ要素は、配置した大きさが変わると `measure` で通知する。
//! 値が `content` の入れ物では、枠と余白の内側に行を置ける大きさと、子が占める大きさ
//! (`contentWidth`、`contentHeight`)を通知する。二つが同じなら中身に合わせた大きさで、
//! SDK はその向きに高さ(幅)の指定がないとみなす。
//! `data-ruvo-anchor`(`x` か `y`)を持つスクロール要素は、見えている先頭の行を同じ位置に残す。
//! SDK の VirtualList が使う。`onLayout` を持つ要素には、位置と大きさを `layout` で通知する。

use std::collections::HashMap;

use ruvo_platform::{JsEngine, NodeId, Platform, Rect, TextSystem};
use serde_json::{Value, json};

use crate::engine::Engine;
use crate::input;
use crate::overflow::starts_at_end;
use crate::tree::{Content, Node, Tree};

/// 配置の後にまとめて送る通知と、前に知らせた大きさ。
#[derive(Default)]
pub(crate) struct Measures {
	/// 最後の二つは子が占める大きさ。`content` でない要素では 0。
	reported: HashMap<NodeId, [f32; 4]>,
	/// `onLayout` で最後に知らせた、親の左上からの位置と大きさ。
	layouts: HashMap<NodeId, Rect>,
	moved: Vec<NodeId>,
	sizes: Vec<NodeId>,
	scrolls: Vec<NodeId>,
}

impl Measures {
	/// まだ送っていない通知があるかを返す。
	pub(crate) fn is_pending(&self) -> bool {
		!self.sizes.is_empty() || !self.moved.is_empty() || !self.scrolls.is_empty()
	}

	/// 配置に合わせて動かした要素の、新しい位置を後で伝える。
	pub(crate) fn note_scrolls(&mut self, moved: Vec<NodeId>) {
		self.scrolls.extend(moved);
	}
}

/// 配置し直す前の、基準の行の位置。
pub(crate) struct Anchor {
	container: NodeId,
	row: NodeId,
	horizontal: bool,
	/// 並びの始まりから数えた、スクロール位置から見た行の先頭。
	offset: f32,
}

/// 要素の属性を返す。
fn prop<'a>(node: &'a Node, name: &str) -> Option<&'a Value> {
	match &node.content {
		Content::Element(data) => data.props.get(name),
		Content::Text(_) => None,
	}
}

/// 並びの始まりから見た、スクロールの位置を返す。逆向きに並べた要素では負の値の符号を変える。
fn scroll_from_start(container: &Node, horizontal: bool) -> f32 {
	let [from_right, from_bottom] = starts_at_end(&container.style);
	let scroll = container.layout.scroll;
	let (at, reversed) = match horizontal {
		true => (scroll.x, from_right),
		false => (scroll.y, from_bottom),
	};

	if reversed { -at } else { at }
}

/// 並びの始まりの端から行までの距離と、行の大きさを返す。
fn row_span(container: &Node, row: &Node, horizontal: bool) -> (f32, f32) {
	let [from_right, from_bottom] = starts_at_end(&container.style);
	let (outer, rect) = (container.layout.rect, row.layout.rect);
	let (start, size, whole, reversed) = match horizontal {
		true => (rect.x, rect.width, outer.width, from_right),
		false => (rect.y, rect.height, outer.height, from_bottom),
	};

	match reversed {
		true => (whole - start - size, size),
		false => (start, size),
	}
}

/// 子が占める大きさ。並びの始まりと終わりの子の端の差で、スクロール量には左右されない。
fn children_size(tree: &Tree, node: &Node) -> (f32, f32) {
	let mut bounds: Option<[f32; 4]> = None;

	for &id in &node.children {
		let Some(child) = tree.get(id) else {
			continue;
		};
		let rect = child.layout.rect;

		// 配置されない子(`display: none` など)は数えない。
		if rect.width == 0.0 && rect.height == 0.0 {
			continue;
		}

		let [left, top, right, bottom] = bounds.unwrap_or([rect.x, rect.y, rect.x, rect.y]);

		bounds = Some([
			left.min(rect.x),
			top.min(rect.y),
			right.max(rect.x + rect.width),
			bottom.max(rect.y + rect.height),
		]);
	}

	bounds.map_or((0.0, 0.0), |[left, top, right, bottom]| {
		(right - left, bottom - top)
	})
}

/// 配置し直す前に、各スクロール要素で見えている先頭の行を覚える。
pub(crate) fn anchors(tree: &Tree, reordered: &[NodeId]) -> Vec<Anchor> {
	let mut anchors = Vec::new();

	for (&container, node) in &tree.nodes {
		let Some(axis) = prop(node, "data-ruvo-anchor").and_then(Value::as_str) else {
			continue;
		};
		let horizontal = axis == "x";
		let scroll = scroll_from_start(node, horizontal);

		// 先頭にいるときと、並べ替えで行そのものを移す配置だけは、スクロール量を保つ。
		if scroll <= 0.0 || reordered.contains(&container) {
			continue;
		}

		for &row in &node.children {
			let Some(child) = tree.get(row) else {
				continue;
			};

			if prop(child, "data-ruvo-measure").is_none() {
				continue;
			}

			let (start, size) = row_span(node, child, horizontal);

			// 追加したばかりの行はまだ大きさがないため、基準にしない。
			if size > 0.0 && start + size > scroll {
				anchors.push(Anchor {
					container,
					row,
					horizontal,
					offset: start - scroll,
				});
				break;
			}
		}
	}

	anchors
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 基準の行が同じ位置に見えるように、スクロール位置を直す。
	pub(crate) fn restore_anchors(&mut self, anchors: Vec<Anchor>) {
		for anchor in anchors {
			let (Some(container), Some(row)) =
				(self.tree.get(anchor.container), self.tree.get(anchor.row))
			else {
				continue;
			};
			let (start, _) = row_span(container, row, anchor.horizontal);
			let next = (start - anchor.offset).max(0.0);

			if next == scroll_from_start(container, anchor.horizontal) {
				continue;
			}

			let [from_right, from_bottom] = starts_at_end(&container.style);
			let Some(node) = self.tree.get_mut(anchor.container) else {
				continue;
			};
			let (scroll, reversed) = match anchor.horizontal {
				true => (&mut node.layout.scroll.x, from_right),
				false => (&mut node.layout.scroll.y, from_bottom),
			};

			*scroll = if reversed { -next } else { next };
			self.measures.scrolls.push(anchor.container);
		}
	}

	/// 配置の後に、大きさが変わった行を集める。
	pub(crate) fn measure_rows(&mut self) {
		let nodes = &self.tree.nodes;

		self.measures
			.reported
			.retain(|id, _| nodes.contains_key(id));

		for (&id, node) in nodes {
			let Some(mode) = prop(node, "data-ruvo-measure") else {
				continue;
			};
			let rect = node.layout.rect;
			let content = mode.as_str() == Some("content");
			let measured = match content {
				true => crate::paint::content_rect(node, rect),
				false => rect,
			};
			let (inner_width, inner_height) = match content {
				true => children_size(&self.tree, node),
				false => (0.0, 0.0),
			};
			let size = [measured.width, measured.height, inner_width, inner_height];

			// 非表示の中の行は配置されない。大きさ 0 と伝えると、SDK が全件を作ってしまう。
			if measured.width == 0.0 && measured.height == 0.0 {
				continue;
			}

			if self.measures.reported.insert(id, size) != Some(size) {
				self.measures.sizes.push(id);
			}
		}

		let listeners = &self.tree.layout_listeners;

		self.measures.layouts.retain(|id, _| listeners.contains(id));

		for &id in listeners {
			// まだ画面につないでいない要素と、隠した要素は配置されない。
			let Some(node) = nodes.get(&id).filter(|node| node.styled) else {
				continue;
			};

			if !input::is_laid_out(&self.tree, id) {
				continue;
			}

			let rect = node.layout.rect;

			if self.measures.layouts.insert(id, rect) != Some(rect) {
				self.measures.moved.push(id);
			}
		}
	}

	/// 行の大きさ、直したスクロール位置の順に SDK へ知らせる。
	pub(crate) fn emit_measures(&mut self) {
		let mut sizes = std::mem::take(&mut self.measures.sizes);
		let scrolls = std::mem::take(&mut self.measures.scrolls);

		sizes.sort_unstable();
		sizes.dedup();

		for id in sizes {
			// 前の通知を受けたアプリが、消していることがある。
			if self.tree.get(id).is_none() {
				continue;
			}

			// 通知前に再配置を挟んだときも、変化の判定に使った最後の値を送る。
			let Some(&[width, height, content_width, content_height]) =
				self.measures.reported.get(&id)
			else {
				continue;
			};
			let content = self
				.tree
				.get(id)
				.and_then(|node| prop(node, "data-ruvo-measure"))
				.and_then(Value::as_str)
				== Some("content");
			let detail = match content {
				true => json!({
					"width": width,
					"height": height,
					"contentWidth": content_width,
					"contentHeight": content_height,
				}),
				false => json!({ "width": width, "height": height }),
			};

			self.emit(id, "measure", detail);
		}

		for id in std::mem::take(&mut self.measures.moved) {
			// 前の通知を受けたアプリが、消していることがある。
			let Some(node) = self.tree.get(id) else {
				continue;
			};
			let rect = node.layout.rect;

			self.emit(
				id,
				"layout",
				json!({
					"x": rect.x,
					"y": rect.y,
					"width": rect.width,
					"height": rect.height,
				}),
			);
		}

		for id in scrolls {
			let Some(node) = self.tree.get(id) else {
				continue;
			};
			let scroll = node.layout.scroll;

			self.emit(id, "scroll", json!({ "left": scroll.x, "top": scroll.y }));
		}
	}
}
