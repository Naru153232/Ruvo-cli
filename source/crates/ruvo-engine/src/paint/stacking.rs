//! CSSの重ね合わせの範囲と、その中で描く順番。
//!
//! 重ね合わせの範囲を作る要素は、中身をまとめて1つの段に置く。位置を指定した子孫と、範囲を作る
//! 子孫は、間にある普通の要素を飛び越えて、最も近い範囲の段になる。
//! 描画と当たり判定は同じ順番を使う。

use std::collections::{HashMap, HashSet};

use ruvo_platform::NodeId;

use super::depth::{is_plane, joins_space};
use crate::containing::ancestors;
use crate::css::style::{Display, Position, Style};
use crate::tree::{Node, Tree};

/// 範囲の中で、普通の並びとは別に描く要素。
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
	pub id: NodeId,
	pub z: i32,
	/// 画面に固定するか。間の要素のスクロールと切り抜きは影響しない。
	pub fixed: bool,
}

/// 画面全体の重ね方。
pub struct Stacking<'a> {
	tree: &'a Tree,
	/// それだけを描くために、重ね合わせの範囲とみなす要素。
	forced: Option<NodeId>,
	/// 画面に固定した要素。キーは、描く範囲の中で代わりに位置を決める要素。
	fixed: HashMap<NodeId, Vec<NodeId>>,
	/// すべての要素より手前に出す要素。奥から並べる。
	top: Vec<Layer>,
	/// 切り抜きとスクロールが及ばない子孫のある要素。
	passed: HashSet<NodeId>,
	/// 外側の切り抜きが、自分には及び、中の一部の要素には及ばない範囲。
	leaky: HashSet<NodeId>,
}

/// 中身をまとめて重ねる要素かを返す。
fn is_context(tree: &Tree, node: &Node) -> bool {
	let (layout, paint) = (&node.style.layout, &node.style.paint);

	node.parent.is_none()
		|| matches!(layout.position, Position::Fixed | Position::Sticky)
		|| paint.opacity < 1.0
		|| paint.holds_fixed()
		|| paint.clip_path.is_some()
		|| paint.mask.is_some()
		|| z_index(tree, node).is_some()
		|| (paint.hides_back && joins_space(tree, node))
		|| keeps_children(node)
}

/// 中身を部品の範囲で描くか。操作部品の印やつまみ、ガラスのまとまりの子は、
/// 変形や背景のぼかしで独立した段になっても、部品を飛び越えさせない。
fn keeps_children(node: &Node) -> bool {
	node.element().is_some_and(|element| {
		element.text("data-control").is_some() || element.text("data-glass-container").is_some()
	})
}

/// 効果のある `z-index` を返す。位置を指定した要素と、flex と grid の子にだけ効く。
fn z_index(tree: &Tree, node: &Node) -> Option<i32> {
	let positioned = node.style.layout.position != Position::Static;
	let holder = node
		.parent
		.and_then(|parent| match tree.get(parent)?.style.layout.display {
			Display::Contents => tree.box_parent(parent),
			_ => Some(parent),
		});
	let parent = holder.and_then(|parent| tree.get(parent));
	let is_item = parent
		.is_some_and(|parent| matches!(parent.style.layout.display, Display::Flex | Display::Grid));

	node.style.paint.z_index.filter(|_| positioned || is_item)
}

/// 文章の横に寄せた要素かを返す。後に続くブロックの背景に隠れないように、普通の並びより手前に描く。
fn is_floating(tree: &Tree, node: &Node) -> bool {
	if !node.style.layout.is_float() {
		return false;
	}

	let holder = node.parent.and_then(|parent| {
		let display = tree.get(parent)?.style.layout.display;

		match display {
			Display::Contents => tree.box_parent(parent),
			_ => Some(parent),
		}
	});

	holder
		.and_then(|parent| tree.get(parent))
		.is_some_and(|parent| parent.style.layout.display == Display::Block)
}

/// 画面に固定する要素かを返す。変形や `filter` のある祖先があれば、その祖先に固定するので含まない。
pub fn is_fixed_to_screen(tree: &Tree, id: NodeId) -> bool {
	let style = &tree.nodes[&id].style;

	style.layout.position == Position::Fixed
		&& (style.paint.top_layer
			|| !tree
				.path(id)
				.skip(1)
				.any(|id| tree.nodes[&id].style.paint.holds_fixed()))
}

/// 表示する子の要素を、`order` を反映した順に返す。
fn children(tree: &Tree, id: NodeId) -> Vec<NodeId> {
	let node = &tree.nodes[&id];
	let mut children: Vec<NodeId> = (node.children.iter().copied())
		.filter(|child| {
			let child = &tree.nodes[child];

			child.element().is_some() && child.style.layout.display != Display::None
		})
		.collect();

	if matches!(node.style.layout.display, Display::Flex | Display::Grid) {
		children.sort_by_key(|child| order(&tree.nodes[child].style));
	}

	children
}

/// 並べ替えの順番を返す。並びから外れた要素は並べ替えない。
fn order(style: &Style) -> i32 {
	match style.layout.is_out_of_flow() {
		true => 0,
		false => style.layout.order,
	}
}

impl<'a> Stacking<'a> {
	/// 画面に固定した要素を、描く範囲ごとに分ける。
	pub fn new(tree: &'a Tree) -> Self {
		let mut stacking = Self {
			tree,
			forced: None,
			fixed: HashMap::new(),
			top: Vec::new(),
			passed: HashSet::new(),
			leaky: HashSet::new(),
		};

		stacking.find_passed();

		let is_shown = |id: &NodeId| {
			tree.path(*id).last() == tree.root
				&& (tree.path(*id)).all(|id| tree.nodes[&id].style.layout.display != Display::None)
				&& is_fixed_to_screen(tree, *id)
		};

		for id in tree.out_of_flow.iter().copied().filter(is_shown) {
			// 根の要素を最前面に回すと、根を描くたびに根を描き直して終わらないので除く。
			if tree.nodes[&id].style.paint.top_layer && tree.root != Some(id) {
				let z = z_index(tree, &tree.nodes[&id]).unwrap_or(0);

				stacking.top.push(Layer { id, z, fixed: true });
				continue;
			}

			let anchor = stacking.anchor(id);

			stacking.fixed.entry(anchor).or_default().push(id);
		}

		// `out_of_flow` は番号の順なので、同じ `z-index` の間では後に作った要素が手前になる。
		stacking.top.sort_by_key(|layer| layer.z);

		for group in stacking.fixed.values_mut() {
			group.sort_by_key(|id| tree.nodes[id].style.paint.z_index.unwrap_or(0));
		}

		stacking
	}

	/// 位置の基準との間にある祖先を、並びから外れた要素ごとに調べる。
	fn find_passed(&mut self) {
		let tree = self.tree;

		for id in tree.out_of_flow.iter().copied() {
			if tree.get(id).is_none() || is_fixed_to_screen(tree, id) {
				continue;
			}

			let skipped: Vec<NodeId> = ancestors(tree, id)
				.take_while(|(_, holds)| !holds)
				.map(|(ancestor, _)| ancestor)
				.collect();
			// 外側から順に見て、切り抜く要素より内側にある範囲を選ぶ。
			let mut clipped = false;

			for ancestor in skipped.into_iter().rev() {
				let node = &tree.nodes[&ancestor];

				if clipped && is_context(tree, node) {
					self.leaky.insert(ancestor);
				}

				clipped |= node.style.clips();
				self.passed.insert(ancestor);
			}
		}
	}

	/// 切り抜きとスクロールが及ばない子孫のある要素かを返す。
	pub fn is_passed(&self, id: NodeId) -> bool {
		self.passed.contains(&id)
	}

	/// 外側の切り抜きを、範囲の中の要素ごとに決める必要があるかを返す。
	pub fn is_leaky(&self, id: NodeId) -> bool {
		self.leaky.contains(&id)
	}

	/// 範囲 `from` から `id` の親までの要素を、外側から順に、その切り抜きとスクロールが `id` に
	/// 及ぶかと合わせて返す。`id` が `from` なら空になる。
	pub fn chain(&self, from: NodeId, id: NodeId) -> Vec<(NodeId, bool)> {
		if id == from {
			return Vec::new();
		}

		let mut chain = Vec::new();

		for step in ancestors(self.tree, id) {
			chain.push(step);

			if step.0 == from {
				break;
			}
		}

		chain.reverse();
		chain
	}

	/// 固定した要素を描く位置を決める要素を返す。自分自身か、祖先の範囲。
	///
	/// 切り抜く要素の中にある範囲では、切り抜きの外に描けない。その範囲のすぐ手前に描く。
	fn anchor(&self, id: NodeId) -> NodeId {
		let mut anchor = id;

		for ancestor in self.tree.path(id).skip(1) {
			let node = &self.tree.nodes[&ancestor];

			if !is_context(self.tree, node) {
				continue;
			}

			if self.is_unclipped(ancestor) {
				break;
			}

			anchor = ancestor;
		}

		anchor
	}

	/// 要素が、どの祖先にも切り抜かれないかを返す。固定した祖先より外側は影響しない。
	/// 根の切り抜きは画面と同じ範囲なので、数えない。
	fn is_unclipped(&self, id: NodeId) -> bool {
		if is_fixed_to_screen(self.tree, id) {
			return true;
		}

		for (ancestor, holds) in ancestors(self.tree, id) {
			let node = &self.tree.nodes[&ancestor];

			if holds && node.style.clips() && node.parent.is_some() {
				return false;
			}

			if is_fixed_to_screen(self.tree, ancestor) {
				return true;
			}
		}

		true
	}

	/// 範囲の中の普通の並びで描く子を返す。
	pub fn in_flow(&self, id: NodeId) -> Vec<NodeId> {
		let mut children = children(self.tree, id);

		children.retain(|child| !self.is_layer(*child));
		children
	}

	/// 普通の並びとは別に描く要素かを返す。
	pub fn is_layer(&self, id: NodeId) -> bool {
		let node = &self.tree.nodes[&id];

		node.style.layout.position != Position::Static
			|| is_context(self.tree, node)
			|| is_floating(self.tree, node)
	}

	/// 重ね合わせの範囲を作る要素かを返す。
	pub fn is_context(&self, id: NodeId) -> bool {
		self.forced == Some(id) || is_context(self.tree, &self.tree.nodes[&id])
	}

	/// `id` を重ね合わせの範囲とみなし、位置を指定した子孫もその中で描く。
	pub fn force_context(&mut self, id: NodeId) {
		self.forced = Some(id);
	}

	/// 範囲を作る要素 `id` の段を、奥から順に返す。`id` 自身の中身は、負の段と0以上の段の間に描く。
	pub fn layers(&self, id: NodeId) -> Vec<Layer> {
		let mut layers = Vec::new();

		self.collect(id, &mut layers);
		// 同じ `z-index` の間では、書かれた順を保つ。
		layers.sort_by_key(|layer| layer.z);

		if Some(id) == self.tree.root {
			layers.extend(self.top.iter().cloned());
		}

		layers
	}

	/// `id` の子孫から、段になる要素を集める。
	fn collect(&self, id: NodeId, layers: &mut Vec<Layer>) {
		for child in children(self.tree, id) {
			let node = &self.tree.nodes[&child];
			let is_fixed = is_fixed_to_screen(self.tree, child);

			// 同じ空間の平面は、奥行きの順に別に描く。
			if is_plane(self.tree, child) {
				continue;
			}

			let z = z_index(self.tree, node).unwrap_or(0);

			if self.is_layer(child) && !is_fixed {
				layers.push(Layer {
					id: child,
					z,
					fixed: false,
				});
			}

			for fixed in self.fixed.get(&child).into_iter().flatten() {
				layers.push(Layer {
					id: *fixed,
					z,
					fixed: true,
				});
			}

			if !is_context(self.tree, node) {
				self.collect(child, layers);
			}
		}
	}
}
