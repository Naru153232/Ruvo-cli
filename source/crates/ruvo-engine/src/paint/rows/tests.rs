//! 長い一覧でも、全行を調べたときの当たり判定と描画候補を保つ。

use std::rc::Rc;

use ruvo_platform::Color;
use serde_json::json;

use super::*;
use crate::css::style::{Outline, Overflow, Position};
use crate::hit::hit;
use crate::paint::stacking::Stacking;
use crate::paint::visible::may_show;

/// 端数があり、行どうしが少し重なる一覧を作る。
fn list() -> Tree {
	let mut tree = Tree::default();

	tree.create(1, "view");
	tree.set_root(1);
	let parent = tree.get_mut(1).unwrap();

	parent.layout.rect = Rect::new(0.0, 0.0, 180.0, 100.0);
	Rc::make_mut(&mut parent.style).layout.overflow_y = Overflow::Scroll;

	for id in 2..=151 {
		tree.create(id, "view");
		tree.insert(1, id, None);

		let row = tree.get_mut(id).unwrap();

		row.layout.rect = Rect::new(0.0, (id - 2) as f32 * 16.375, 180.0, 17.0);
	}

	tree.needs_layout = false;
	tree
}

/// 順序が同じ行では後ろが手前になる。行の境界、途中、末尾で全件調べた結果と比較する。
#[test]
fn hit_matches_full_search_at_fractional_coordinates() {
	let mut tree = list();

	for top in [0.0, 16.375, 613.25, 1952.0, 2356.25] {
		tree.get_mut(1).unwrap().layout.scroll.y = top;
		let sample = |tree: &Tree| {
			(0..=400)
				.map(|i| {
					hit(
						tree,
						Point {
							x: 45.0,
							y: i as f32 * 0.25,
						},
					)
				})
				.collect::<Vec<_>>()
		};

		tree.rows.clear();
		let expected = sample(&tree);

		tree.index_rows(1);
		assert!(tree.simple_rows(1).is_some());
		assert_eq!(sample(&tree), expected);
	}
}

/// 大きな輪郭が行の外に届く場合も、実際に描画される候補を漏らさない。
#[test]
fn includes_every_visible_row_with_spill() {
	let mut tree = list();

	Rc::make_mut(&mut tree.get_mut(76).unwrap().style)
		.paint
		.outline = Some(Outline {
		width: 12.0,
		offset: 160.5,
		color: Color::WHITE,
	});
	tree.index_rows(1);
	let rows = tree.simple_rows(1).unwrap();
	let ids = &tree.nodes[&1].children;
	let stacking = Stacking::new(&tree);
	let clip = Rect::new(0.0, 10.0, 180.0, 100.0);

	for y in [0.0, -984.5, -1213.75, -1368.0, -2300.125] {
		let candidates = rows.candidates(&tree, ids, Window::Paint(y, Some(clip)));

		assert!(candidates.len() < ids.len() / 2);

		for &id in ids {
			let at = Point {
				x: 0.0,
				y: y + tree.nodes[&id].layout.rect.y,
			};

			if may_show(&tree, &stacking, id, at, clip, false) {
				assert!(candidates.contains(&id), "行 {id}、原点 {y}");
			}
		}
	}
}

/// 順序、独立した段、タップの拡張、親子の変更では、通常の調べ方へ戻す。
#[test]
fn rejects_reordering_and_separate_layers_and_invalidates_early() {
	let mut tree = list();

	tree.get_mut(5).unwrap().layout.rect.y = -10.0;
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_none());
	let row = tree.get_mut(5).unwrap();

	row.layout.rect.y = 48.0;
	Rc::make_mut(&mut row.style).layout.position = Position::Sticky;
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_none());
	Rc::make_mut(&mut tree.get_mut(5).unwrap().style)
		.layout
		.position = Position::Static;
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_some());
	tree.set_prop(15, "hitSlop", &json!("14 5 3 1"));
	assert!(tree.simple_rows(1).is_none());
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_none());

	let mut tree = list();

	tree.index_rows(1);
	tree.insert(1, 151, Some(2));
	assert!(tree.simple_rows(1).is_none());
}

/// はみ出す孫やひ孫も手前で当たり、そのタップ範囲が変わったら配置前に索引を外す。
#[test]
fn nested_rows_keep_overflowing_buttons_and_invalidate_on_touch_changes() {
	let mut tree = list();

	tree.create(200, "view");
	tree.insert(78, 200, None);
	tree.get_mut(200).unwrap().layout.rect = Rect::new(0.0, -85.5, 150.0, 25.0);
	tree.create(201, "button");
	tree.insert(200, 201, None);
	tree.get_mut(201).unwrap().layout.rect = Rect::new(0.0, -54.75, 100.0, 20.0);
	tree.needs_layout = false;

	// 絵とボタンは画面内だが、行そのものは画面外。
	tree.get_mut(1).unwrap().layout.scroll.y = 1090.0;
	let point = Point { x: 15.0, y: 20.0 };
	let target = hit(&tree, point);

	assert_eq!(target, Some(201));
	tree.index_rows(1);
	let rows = tree.simple_rows(1).unwrap();
	let clip = Rect::new(0.0, 0.0, 180.0, 100.0);
	let visible = rows.candidates(
		&tree,
		&tree.nodes[&1].children,
		Window::Paint(-1090.0, Some(clip)),
	);

	assert!(visible.contains(&78));
	assert_eq!(hit(&tree, point), target);
	tree.set_prop(201, "hitSlop", &json!("16 0 0 0"));
	assert!(tree.simple_rows(1).is_none());
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_none());
}

/// 孫の位置指定や、内側のスクロールと固定表示を見落とさない。
#[test]
fn nested_layers_never_use_the_index() {
	let mut tree = list();

	tree.create(200, "view");
	tree.insert(24, 200, None);
	tree.needs_layout = false;
	let inner = tree.get_mut(200).unwrap();

	Rc::make_mut(&mut inner.style).layout.overflow_y = Overflow::Scroll;
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_none());
	let inner = &mut Rc::make_mut(&mut tree.get_mut(200).unwrap().style).layout;

	inner.overflow_y = Overflow::Visible;
	inner.position = Position::Fixed;
	tree.index_rows(1);
	assert!(tree.simple_rows(1).is_none());
}
