//! `position: sticky` の位置。配置した位置を覚えておき、スクロールに合わせて枠をずらす。
//! 枠そのものを動かすので、描画と当たり判定は同じ位置を使う。

use ruvo_platform::{NodeId, Point, Rect};

use crate::css::style::Position;
use crate::css::value::Length;
use crate::overflow::Bounds;
use crate::tree::{Node, Tree};

/// ずらす前の位置と、ずらした後の位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stuck {
	base: Point,
	applied: Point,
}

impl Stuck {
	/// ずらす前の位置を返す。`rect` は今の枠で、配置し直されていればその位置が新しい。
	pub fn base(&self, rect: Rect) -> Point {
		match (rect.x, rect.y) == (self.applied.x, self.applied.y) {
			true => self.base,
			false => Point {
				x: rect.x,
				y: rect.y,
			},
		}
	}
}

/// すべての要素の位置を、今のスクロールに合わせる。
pub fn apply(tree: &mut Tree) {
	// 固定する要素がなければ、全体を調べない。配置の更新と当たり判定のたびに呼ばれる。
	let Some(root) = tree.root.filter(|_| !tree.sticky.is_empty()) else {
		return;
	};

	visit(tree, root, root, Point::default());

	let nodes = &tree.nodes;

	tree.sticky.retain(|id| {
		nodes.get(id).is_some_and(|node| {
			node.style.layout.position == Position::Sticky || node.layout.stuck.is_some()
		})
	});
}

/// `id` と子孫を調べる。`origin` は、スクロールする祖先 `scroller` から見た親の位置。
fn visit(tree: &mut Tree, id: NodeId, scroller: NodeId, origin: Point) {
	restore(tree, id);

	let Some(node) = tree.nodes.get(&id) else {
		return;
	};

	if node.style.layout.position == Position::Sticky {
		stick(tree, id, scroller, origin);
	}

	let node = &tree.nodes[&id];
	let layout = &node.style.layout;
	let scrolls = layout.scrolls();
	let rect = node.layout.rect;
	let (scroller, origin) = match scrolls || id == scroller {
		true => (id, Point::default()),
		false => (
			scroller,
			Point {
				x: origin.x + rect.x,
				y: origin.y + rect.y,
			},
		),
	};
	// 調べる間に子の並びは変わらないので、番号で引いて、並びを複製しない。
	for index in 0..node.children.len() {
		let child = tree.nodes[&id].children[index];

		visit(tree, child, scroller, origin);
	}
}

/// ずらした位置を元に戻す。配置し直されていれば、新しい位置をそのまま使う。
fn restore(tree: &mut Tree, id: NodeId) {
	let Some(node) = tree.nodes.get_mut(&id) else {
		return;
	};
	let Some(stuck) = node.layout.stuck.take() else {
		return;
	};
	let base = stuck.base(node.layout.rect);

	(node.layout.rect.x, node.layout.rect.y) = (base.x, base.y);
}

/// 1つの軸で、ずらす量を決めるための値。位置はスクロールする要素の中身の座標で表す。
struct Axis {
	/// 左か上、右か下の順の、`top` などの指定。
	inset: [Option<Length>; 2],
	/// 枠の始まりと終わり。
	item: [f32; 2],
	/// 見えている範囲から、スクロールする要素の余白を除いた始まりと終わり。
	view: [f32; 2],
	/// 枠が動ける範囲の始まりと終わり。自分の余白は除いてある。
	room: [f32; 2],
}

impl Axis {
	/// ずらす量を返す。両方の端を守れないときは、左と上を優先する。
	fn shift(&self) -> f32 {
		let [start, end] = self.item;
		let [view_start, view_end] = self.view;
		let [near, far] = (self.inset).map(|inset| Some(inset?.resolve(view_end - view_start)));
		let mut delta: f32 = 0.0;

		if let Some(far) = far {
			delta = delta.min(view_end - far - end);
		}

		if let Some(near) = near {
			delta = delta.max(view_start + near - start);
		}

		let low = (self.room[0] - start).min(0.0);
		let high = (self.room[1] - end).max(0.0);

		delta.clamp(low, high)
	}
}

/// 指定した端からはみ出さないように、親の中身の範囲でずらす。
fn stick(tree: &mut Tree, id: NodeId, scroller: NodeId, origin: Point) {
	let node = &tree.nodes[&id];
	let Some(parent) = node.parent else {
		return;
	};
	let (rect, style) = (node.layout.rect, &node.style.layout);
	let view = &tree.nodes[&scroller];
	let container = &tree.nodes[&parent];
	// 枠線の内側の範囲。
	let inside = |node: &Node| {
		let Rect { width, height, .. } = node.layout.rect;
		let frame = Rect::new(0.0, 0.0, width, height);

		Bounds::new(frame.inset(node.style.layout.border_insets()))
	};
	// スクロールする要素の子は、スクロールして見せる範囲の中を動く。
	let room = match parent == scroller {
		true => container.layout.extent,
		false => inside(container),
	};
	let padding = container.layout.padding;
	let width = room.right - room.left - padding[1] - padding[3];
	let margin = |side: usize| style.margin[side].map_or(0.0, |margin| margin.resolve(width));
	let axis = |start: usize, end: usize, item: [f32; 3], seen: [f32; 3], room: [f32; 2]| {
		let [origin, at, size] = item;
		let [scrolled, from, to] = seen;

		Axis {
			inset: [style.inset[start], style.inset[end]],
			item: [origin + at, origin + at + size],
			view: [
				scrolled + from + view.layout.padding[start],
				scrolled + to - view.layout.padding[end],
			],
			room: [
				origin + room[0] + padding[start] + margin(start),
				origin + room[1] - padding[end] - margin(end),
			],
		}
	};
	let (seen, scroll) = (inside(view), view.layout.scroll);
	let x = axis(
		3,
		1,
		[origin.x, rect.x, rect.width],
		[scroll.x, seen.left, seen.right],
		[room.left, room.right],
	);
	let y = axis(
		0,
		2,
		[origin.y, rect.y, rect.height],
		[scroll.y, seen.top, seen.bottom],
		[room.top, room.bottom],
	);
	let applied = Point {
		x: rect.x + x.shift(),
		y: rect.y + y.shift(),
	};
	let layout = &mut tree.nodes.get_mut(&id).expect("調べた要素").layout;

	layout.stuck = Some(Stuck {
		base: Point {
			x: rect.x,
			y: rect.y,
		},
		applied,
	});
	(layout.rect.x, layout.rect.y) = (applied.x, applied.y);
}
