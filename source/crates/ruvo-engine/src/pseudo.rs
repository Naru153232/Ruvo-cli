//! `::before` と `::after` の箱。もとの要素の最初と最後の子として、ツリーに持つ。
//!
//! 番号は JS が使わない範囲に作るので、JS の操作は届かない。押した先や文字の持ち主は、
//! [`origin`] でもとの要素にする。

use ruvo_platform::NodeId;
use serde_json::Value;

use crate::svg;
use crate::tree::{Content, ElementData, Node, Tree};

/// 擬似要素の番号の始まり。JSON の数値でも丸められない大きさにする。
const FIRST: NodeId = 1 << 52;

/// `::before` (0) か `::after` (1) の要素の番号を返す。2 を足すと、その中の文字の番号になる。
pub fn id(host: NodeId, which: usize) -> NodeId {
	FIRST | (host << 2) | which as NodeId
}

/// 擬似要素か、その中の文字の番号かを返す。
pub fn is_generated(id: NodeId) -> bool {
	id >= FIRST
}

/// 擬似要素なら、もとの要素の番号を返す。ほかはそのまま返す。
pub fn origin(id: NodeId) -> NodeId {
	match is_generated(id) {
		true => (id - FIRST) >> 2,
		false => id,
	}
}

/// 中身を足せる要素かを返す。入力欄、画像、図形、OS の部品には作らない。
pub fn allows(element: &ElementData) -> bool {
	let tag = &*element.tag;

	!matches!(tag, "input" | "textarea" | "image" | "video" | "canvas")
		&& (tag == "text" || !svg::is_part(tag))
		&& element.text("view").is_none()
}

impl Tree {
	/// 擬似要素を作るか直して、中の文字を `text` にする。
	pub fn set_generated(&mut self, host: NodeId, which: usize, text: &str) {
		let element = id(host, which);
		let words = element + 2;

		if !self.nodes.contains_key(&element) {
			let tag = ["::before", "::after"][which];
			let mut node = Node::new(Content::Element(Box::new(ElementData {
				tag: tag.into(),
				..Default::default()
			})));
			let Some(parent) = self.nodes.get_mut(&host) else {
				return;
			};
			let at = [0, parent.children.len()][which];

			parent.children.insert(at, element);
			node.parent = Some(host);
			self.nodes.insert(element, Box::new(node));
			self.has_generated = true;
			self.invalidate_runs(element);
		}

		// 飾りだけの箱は、読み上げの一覧に出さない。
		if let Some(data) = self.get_mut(element).and_then(Node::element_mut) {
			match text.is_empty() {
				true => data.props.insert("aria-hidden", Value::Bool(true)),
				false => data.props.remove("aria-hidden"),
			};
		}

		let current = match self.nodes.get(&words).map(|node| &node.content) {
			Some(Content::Text(current)) => Some(current == text),
			_ => None,
		};

		match current {
			Some(true) => {}
			Some(false) if !text.is_empty() => self.set_text(words, text),
			Some(false) => self.drop_generated(words),
			None if !text.is_empty() => {
				let mut node = Node::new(Content::Text(text.to_owned()));

				node.parent = Some(element);
				self.nodes.insert(words, Box::new(node));

				if let Some(parent) = self.nodes.get_mut(&element) {
					parent.children.push(words);
				}

				self.invalidate_runs(words);
			}
			None => {}
		}
	}

	/// 擬似要素か、その中の文字を消す。なければ何もしない。
	pub fn drop_generated(&mut self, id: NodeId) {
		let Some(parent) = self.nodes.get(&id).and_then(|node| node.parent) else {
			return;
		};

		self.invalidate_runs(id);

		if let Some(node) = self.nodes.get_mut(&parent) {
			node.children.retain(|child| *child != id);
		}

		// 親から外しておくと、`remove` は兄弟の計算し直しを頼まない。
		if let Some(node) = self.nodes.get_mut(&id) {
			node.parent = None;
		}

		self.remove(id);
	}

	/// 末尾の `::after` の位置を返す。子は、その前へ足す。
	pub fn end_of_children(&self, parent: NodeId) -> usize {
		let Some(node) = self.nodes.get(&parent) else {
			return 0;
		};
		let after = node.children.last() == Some(&id(parent, 1));

		node.children.len() - usize::from(after)
	}
}
