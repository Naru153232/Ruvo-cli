//! 完了したアニメーターと、いま表示中の画面遷移が同じときだけ所有権を取り出す。

use std::cell::RefCell;

/// 前の画面の遅い通知が、次の画面の写しを手放すのを防ぐ。
/// ビューの取り外しで同じ場所を再び参照できるよう、値を返す前に借用を終える。
pub fn take_completed<T, A>(
	slot: &RefCell<Option<T>>,
	completed: &A,
	animator: impl Fn(&T) -> Option<&A>,
) -> Option<T> {
	slot.borrow_mut()
		.take_if(|item| animator(item).is_some_and(|active| std::ptr::eq(active, completed)))
}

#[cfg(test)]
mod tests {
	use std::rc::Rc;

	use super::*;

	/// 内容が同じでも別のアニメーターの完了では消さず、自分の完了で写しを一度だけ手放す。
	#[test]
	fn only_the_current_animation_releases_the_snapshot() {
		let old = Rc::new(1);
		let active = Rc::new(1);
		let snapshot = Rc::new(());
		let weak = Rc::downgrade(&snapshot);
		let slot = RefCell::new(Some((active.clone(), snapshot)));
		let finish = |done: &i32| take_completed(&slot, done, |item| Some(item.0.as_ref()));

		assert!(finish(&old).is_none());
		assert!(weak.upgrade().is_some());
		drop(finish(&active).unwrap());
		assert!(weak.upgrade().is_none());
		assert!(finish(&active).is_none());
	}
}
