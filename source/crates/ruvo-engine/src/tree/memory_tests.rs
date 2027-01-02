//! 警告時に不要な領域だけを回収し、同じ木を使い続けられることを調べる。

use super::{Content, Tree};
use crate::text::build_items;

/// 大きな画面を閉じた後だけノード表を縮める。残った要素の番号や内容は変えない。
#[test]
fn sparse_table_releases_spare_capacity() {
	let mut tree = Tree::default();

	for id in 1..=1024 {
		tree.create(id, "view");
	}

	let full = tree.nodes.capacity();

	tree.release_spare_memory();
	assert_eq!(tree.nodes.capacity(), full);
	tree.nodes.retain(|&id, _| id == 1);
	tree.release_spare_memory();
	assert!(tree.nodes.capacity() < 256);
	assert!(tree.get(1).is_some());
	assert_eq!(tree.nodes.len(), 1);
}

/// 取り外した文字の段落を次の配置まで残さず、使用中のものは保持する。
#[test]
fn invalidated_runs_are_dropped_before_the_next_layout() {
	let mut tree = Tree::default();

	tree.create(1, "view");
	tree.create_text(2, "本文");
	tree.insert(1, 2, None);
	let (items, runs) = build_items(&mut tree, 1);
	let layout = &mut tree.get_mut(1).unwrap().layout;

	layout.cache.items = Some(items.into());
	layout.runs = runs;
	tree.release_spare_memory();
	assert_eq!(tree.nodes[&1].layout.runs[0].text(), "本文");
	tree.remove(2);
	tree.release_spare_memory();
	assert!(tree.nodes[&1].layout.runs.is_empty());
}

/// 長文が短くなったときだけ大きな余白を回収する。通常の書き換えでは容量を再利用する。
#[test]
fn only_sparse_large_strings_shrink_on_warning() {
	let mut tree = Tree::default();
	let long = "あ".repeat(64 * 1024);

	for (id, source, value) in [
		(1, long.as_str(), "短い"),
		(2, long.as_str(), long.as_str()),
		(3, "そのまま残る小さな容量", "短い"),
	] {
		tree.create_text(id, source);
		tree.set_text(id, value);
		let before = text(&tree, id).capacity();

		assert!(before >= source.len());
		tree.release_spare_memory();
		let after = text(&tree, id);

		assert_eq!(after, value);
		if id == 1 {
			assert!(after.capacity() < before / 4);
		} else {
			assert_eq!(after.capacity(), before);
		}
	}
}

/// 生存中の文字列とその容量を見る。
fn text(tree: &Tree, id: ruvo_platform::NodeId) -> &String {
	let Content::Text(text) = &tree.nodes[&id].content else {
		panic!("文字列の要素が必要");
	};

	text
}
