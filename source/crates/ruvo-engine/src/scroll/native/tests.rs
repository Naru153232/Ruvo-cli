//! OS の表示を重ねる候補が、属性やツリーを変更した後も実際の要素と一致することを調べる。

use std::rc::Rc;

use serde_json::json;

use super::{Display, Tree, surfaces};

/// 属性の併用、タグ自体で重ねる場合、重複した作成、番号の再利用を調べる。
#[test]
fn tracks_surface_kinds_and_property_changes() {
	let mut tree = Tree::default();

	tree.create(1, "view");
	tree.create(1, "video");
	for (id, tag) in [(2, "video"), (3, "native"), (4, "input"), (5, "textarea")] {
		tree.create(id, tag);
		tree.insert(1, id, None);
	}

	assert_eq!(surfaces(&tree, 1).collect::<Vec<_>>(), [2, 3]);
	tree.set_prop(1, "data-control", &json!("button"));
	tree.set_prop(1, "data-glass", &json!(""));
	tree.set_prop(1, "data-control", &json!(null));
	assert_eq!(surfaces(&tree, 1).collect::<Vec<_>>(), [1, 2, 3]);

	tree.set_prop(1, "data-glass", &json!(false));
	tree.set_prop(2, "data-control", &json!(null));
	assert_eq!(surfaces(&tree, 1).collect::<Vec<_>>(), [2, 3]);
	tree.remove(1);
	assert!(tree.surfaces.is_empty());
	tree.create(2, "view");
	assert_eq!(surfaces(&tree, 2).count(), 0);
}

/// 親や並びの変更と非表示を、次の問い合わせに反映する。
#[test]
fn follows_visibility_and_reparenting() {
	let mut tree = Tree::default();

	for id in 1..=4 {
		tree.create(id, "view");
	}

	tree.create(5, "video");
	tree.insert(1, 2, None);
	tree.insert(1, 3, None);
	tree.insert(2, 4, None);
	tree.insert(4, 5, None);
	assert_eq!(surfaces(&tree, 2).next(), Some(5));
	tree.insert(1, 3, Some(2));
	tree.insert(3, 4, None);
	assert_eq!(surfaces(&tree, 2).next(), None);
	assert_eq!(surfaces(&tree, 3).next(), Some(5));

	let style = tree.get(4).unwrap().style.clone();
	Rc::make_mut(&mut tree.get_mut(4).unwrap().style)
		.layout
		.display = Display::None;
	assert_eq!(surfaces(&tree, 1).next(), None);
	assert_eq!(surfaces(&tree, 4).next(), None);
	tree.get_mut(4).unwrap().style = style;
	assert_eq!(surfaces(&tree, 3).next(), Some(5));
}
