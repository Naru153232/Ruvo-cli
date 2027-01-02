//! スタイルの初期値と共有、古い値の入れ替えを確認する。

use std::rc::Rc;

use super::{RECENT_STYLES, RecentStyles, Style};

/// 値の同じスタイルは同じ領域を共有し、違うスタイルは別の領域になる。
#[test]
fn equal_styles_share_one_allocation() {
	let mut recent = RecentStyles::default();
	let mut wide = Style::default();

	wide.layout.grow = 2.0;
	let first = recent.share(Style::default());
	let second = recent.share(Style::default());
	let other = recent.share(wide.clone());

	assert!(Rc::ptr_eq(&first, &second));
	assert!(!Rc::ptr_eq(&first, &other));
	assert_eq!(*other, wide);
}

/// 覚える数を超えて古いものを忘れても、返す値は正しい。
#[test]
fn forgotten_styles_are_still_correct() {
	let mut recent = RecentStyles::default();

	for grow in 0..RECENT_STYLES * 2 {
		let mut style = Style::default();

		style.layout.grow = grow as f32;
		assert_eq!(*recent.share(style.clone()), style);
	}

	assert_eq!(recent.styles.len(), RECENT_STYLES);
	assert_eq!(*recent.share(Style::default()), Style::default());
}

/// 初期値は、呼ぶたびに確保しない。
#[test]
fn initial_style_is_shared() {
	assert!(Rc::ptr_eq(&Style::initial(), &Style::initial()));
	assert_eq!(*Style::initial(), Style::default());
}
