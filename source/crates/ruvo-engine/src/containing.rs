//! 位置の基準になる祖先と、切り抜きとスクロールが及ぶ範囲。
//!
//! `position: absolute` と `fixed` の要素には、自分と基準の間にある祖先の切り抜きとスクロールが
//! 及ばない。配置、描画、当たり判定、スクロールは、どれもここの答えを使う。

use ruvo_platform::NodeId;

use crate::css::style::Position;
use crate::paint::stacking::is_fixed_to_screen;
use crate::tree::{Node, Tree};

/// 位置と大きさの基準。
#[derive(Clone, Copy)]
pub enum Basis {
	/// 画面。
	Screen,
	/// 変形や `filter` のある、最も近い祖先。
	Holder,
	/// 位置を指定した最も近い祖先。`Holder` になる祖先も含む。
	Positioned,
}

impl Basis {
	/// 並びから外れた要素の基準を返す。並びの中の要素なら `None`。
	pub fn of(tree: &Tree, id: NodeId) -> Option<Self> {
		match tree.nodes[&id].style.layout.position {
			Position::Absolute => Some(Self::Positioned),
			Position::Fixed if is_fixed_to_screen(tree, id) => Some(Self::Screen),
			Position::Fixed => Some(Self::Holder),
			_ => None,
		}
	}

	/// 祖先が基準になるかを返す。
	pub fn accepts(self, node: &Node) -> bool {
		let holds = node.style.paint.holds_fixed();
		let positioned = node.style.layout.position != Position::Static || node.parent.is_none();

		match self {
			Self::Screen => false,
			Self::Holder => holds,
			Self::Positioned => holds || positioned,
		}
	}
}

/// 祖先を内側から順に、その切り抜きとスクロールが `id` に及ぶかと合わせて返す。
pub fn ancestors(tree: &Tree, id: NodeId) -> impl Iterator<Item = (NodeId, bool)> + '_ {
	let mut path = tree.path(id);
	let mut basis = path.next().and_then(|id| Basis::of(tree, id));

	path.map(move |ancestor| {
		if basis.is_some_and(|basis| basis.accepts(&tree.nodes[&ancestor])) {
			basis = None;
		}

		let holds = basis.is_none();

		if holds {
			basis = Basis::of(tree, ancestor);
		}

		(ancestor, holds)
	})
}

/// `id` の上での操作でスクロールしうる要素を、内側から順に返す。画面に固定した要素の上でも、
/// ブラウザーと同じように根は動く。ただし重ねた部品 (`data-ruvo-modal`) より後ろは動かさない。
pub fn scrollers(tree: &Tree, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
	let mut inside = !tree.modals.contains(&id);
	let outer = ancestors(tree, id)
		.take_while(move |(ancestor, _)| {
			let keeps = inside;

			inside = keeps && !tree.modals.contains(ancestor);
			keeps
		})
		.filter(|(ancestor, holds)| *holds || Some(*ancestor) == tree.root)
		.map(|(ancestor, _)| ancestor);

	tree.path(id).take(1).chain(outer)
}
