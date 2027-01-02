//! 1 回のスタイル照合で使う兄弟要素の位置と、一般兄弟結合子の照合結果。

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::rc::Rc;

use ruvo_platform::NodeId;

use super::{ElementRef, IdHasher, Tree};
use crate::css::selector::Selector;
use crate::pseudo;

type ById<V> = HashMap<NodeId, V, BuildHasherDefault<IdHasher>>;

/// 兄弟の条件を調べた親だけに作る。照合中に増減する擬似要素は最初から数えない。
#[derive(Default)]
pub(crate) struct SiblingIndex {
	families: RefCell<ById<Rc<Family>>>,
}

struct Family {
	ids: Vec<NodeId>,
	positions: ById<usize>,
	// 照合中はシートが不変なので、セレクターのアドレスと結合子の位置で条件を区別できる。
	// アドレスは比較だけに使い、シートが変わる前に索引ごと捨てる。
	prefixes: RefCell<HashMap<(*const Selector, usize), Prefix>>,
}

#[derive(Clone, Copy)]
enum Prefix {
	/// 先頭からこの個数までは一致しなかった。
	Checked(usize),
	/// 最初に一致した位置。以降を調べる必要はない。
	Found(usize),
}

pub(super) struct Position {
	family: Rc<Family>,
	at: usize,
}

impl Family {
	/// 文字列と擬似要素を除く子を、ツリーの順で一度だけ数える。
	fn new(tree: &Tree, children: &[NodeId]) -> Self {
		let mut ids = Vec::new();
		let mut positions = ById::default();

		for &id in children {
			if !pseudo::is_generated(id) && tree.nodes[&id].element().is_some() {
				positions.insert(id, ids.len());
				ids.push(id);
			}
		}

		Self {
			ids,
			positions,
			prefixes: RefCell::default(),
		}
	}
}

impl ElementRef<'_> {
	/// 兄弟がありうる要素について、同じ親の子の中での位置を引く。
	pub(super) fn position(self) -> Option<Position> {
		let parent = self.node().parent?;
		let children = &self.tree.nodes[&parent].children;

		if children.len() < 2 {
			return None;
		}

		let mut families = self.index.families.borrow_mut();
		let family = families
			.entry(parent)
			.or_insert_with(|| Rc::new(Family::new(self.tree, children)));
		let at = *family.positions.get(&self.id)?;

		Some(Position {
			family: Rc::clone(family),
			at,
		})
	}
}

impl Position {
	/// 直前の要素を返す。
	pub(super) fn previous(&self) -> Option<NodeId> {
		Some(self.family.ids[self.at.checked_sub(1)?])
	}

	/// 前後の要素数を返す。
	pub(super) fn counts(&self) -> (usize, usize) {
		(self.at, self.family.ids.len() - self.at - 1)
	}

	/// `~` の左側が一致する最初の兄弟を探す。照合の順序によらず各候補を 1 回だけ調べる。
	pub(super) fn any_before(
		&self,
		selector: &Selector,
		part: usize,
		matches: impl Fn(NodeId) -> bool,
	) -> bool {
		let key = (std::ptr::from_ref(selector), part);
		let prefixes = &self.family.prefixes;
		// 左側にさらに `~` があってもよいよう、照合の前に借用を終える。
		let start = match prefixes.borrow().get(&key).copied() {
			Some(Prefix::Found(first)) => return first < self.at,
			Some(Prefix::Checked(count)) => count,
			None => 0,
		};

		if start >= self.at {
			return false;
		}

		let found = (start..self.at).find(|&index| matches(self.family.ids[index]));
		let prefix = found.map_or(Prefix::Checked(self.at), Prefix::Found);

		prefixes.borrow_mut().insert(key, prefix);
		found.is_some()
	}
}

#[cfg(test)]
mod tests {
	use std::cell::Cell;

	use super::*;
	use crate::css::selector::Element;
	use crate::css::sheet::parse_sheet;

	/// 末尾から照合しても、見つからない条件は各候補を 1 回しか調べない。
	#[test]
	fn each_candidate_is_tested_at_most_once() {
		let mut tree = Tree::default();
		let sheet = parse_sheet(".absent ~ .row { color: red }");
		let selector = &sheet.rules[0].selectors[0];
		let index = &SiblingIndex::default();
		let calls = Cell::new(0);

		tree.create(1, "view");

		for id in 2..=1001 {
			tree.create(id, "view");
			tree.insert(1, id, None);
		}

		for id in (2..=1001).rev() {
			let row = ElementRef {
				tree: &tree,
				id,
				index,
			};

			assert_eq!(row.siblings(), ((id - 2) as usize, (1001 - id) as usize));
			assert!(!row.any_previous(selector, 1, |_| {
				calls.set(calls.get() + 1);
				false
			}));
		}

		assert_eq!(calls.get(), 999);
		assert_eq!(index.families.borrow().len(), 1);
	}
}
