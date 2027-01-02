//! 画面に触れている指と pointerId の対応を担当する。
//!
//! 主な機能
//! - 触れてから離れるまで変わらない番号の割り当て
//! - 画面の切り替えなどで取り残された指の回収と、その取り消しに使う値の保持
//!
//! UITouch は 1 本の指が触れている間だけ同じオブジェクトになり、離れると再利用される。
//! そのためアドレスは識別にだけ使い、参照はしない。番号は再利用しない。

use ruvo_platform::PointerKind;

/// 離れた知らせが届かなかった指。最後の位置で取り消しを送る。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lost {
	pub id: u32,
	pub kind: PointerKind,
	pub x: f32,
	pub y: f32,
}

/// 触れている指の一覧。同時に触れる本数は少ないため、線形に探す。
#[derive(Debug, Default)]
pub struct Pointers {
	active: Vec<(usize, Lost)>,
	last_id: u32,
}

impl Pointers {
	/// 触れ始めた指に新しい番号を割り当てる。
	pub fn begin(&mut self, touch: usize) -> u32 {
		self.active.retain(|(key, _)| *key != touch);
		// 0 は「指定なし」と紛らわしいので使わない。
		self.last_id = self.last_id.checked_add(1).unwrap_or(1);
		let state = Lost {
			id: self.last_id,
			kind: PointerKind::Touch,
			x: 0.0,
			y: 0.0,
		};

		self.active.push((touch, state));
		self.last_id
	}

	/// 触れている指の種類と、最後の位置を覚える。
	pub fn track(&mut self, touch: usize, kind: PointerKind, x: f32, y: f32) {
		if let Some((_, state)) = self.active.iter_mut().find(|(key, _)| *key == touch) {
			(state.kind, state.x, state.y) = (kind, x, y);
		}
	}

	/// 同じオブジェクトに残っている前の指を取り出す。新しい指を割り当てる前に呼ぶ。
	pub fn take(&mut self, touch: usize) -> Option<Lost> {
		let index = self.active.iter().position(|(key, _)| *key == touch)?;

		Some(self.active.swap_remove(index).1)
	}

	/// `is_live` が偽の指を取り出す。マウスは指と別の知らせで届き得るので残す。
	pub fn take_lost(&mut self, is_live: impl Fn(usize) -> bool) -> Vec<Lost> {
		let mut lost = Vec::new();

		self.active.retain(|(key, state)| {
			let keeps = state.kind == PointerKind::Mouse || is_live(*key);

			if !keeps {
				lost.push(*state);
			}

			keeps
		});

		lost
	}

	/// 触れている指がないかを返す。
	pub fn is_empty(&self) -> bool {
		self.active.is_empty()
	}

	/// 触れている指の番号を返す。
	pub fn get(&self, touch: usize) -> Option<u32> {
		self.active
			.iter()
			.find(|(key, _)| *key == touch)
			.map(|(_, state)| state.id)
	}

	/// 離れた指の番号を返し、対応を消す。
	pub fn end(&mut self, touch: usize) -> Option<u32> {
		self.take(touch).map(|state| state.id)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 複数の指が別の番号になり、途中で離れても残りの番号は変わらない。
	#[test]
	fn keeps_ids_while_touching() {
		let mut pointers = Pointers::default();
		let (a, b) = (pointers.begin(0x10), pointers.begin(0x20));

		assert_ne!(a, b);
		assert_eq!(pointers.end(0x10), Some(a));
		assert_eq!(pointers.get(0x20), Some(b));
		assert_eq!(pointers.get(0x10), None);
		assert_eq!(pointers.end(0x10), None);
	}

	/// 再利用されたオブジェクトは、前の指とは別の番号になる。
	#[test]
	fn reused_object_gets_new_id() {
		let mut pointers = Pointers::default();
		let first = pointers.begin(0x10);

		pointers.end(0x10);
		assert_ne!(pointers.begin(0x10), first);
	}

	/// 一覧にない指だけを、最後の位置と一緒に取り出す。
	#[test]
	fn takes_lost_touches() {
		let mut pointers = Pointers::default();
		let (a, b) = (pointers.begin(0x10), pointers.begin(0x20));

		pointers.track(0x10, PointerKind::Touch, 60.0, 655.0);

		let lost = pointers.take_lost(|key| key == 0x20);

		assert_eq!(
			lost,
			[Lost {
				id: a,
				kind: PointerKind::Touch,
				x: 60.0,
				y: 655.0,
			}]
		);
		assert_eq!(pointers.get(0x10), None);
		assert_eq!(pointers.get(0x20), Some(b));
	}

	/// マウスは一覧になくても残す。
	#[test]
	fn keeps_mouse_pointer() {
		let mut pointers = Pointers::default();
		let id = pointers.begin(0x10);

		pointers.track(0x10, PointerKind::Mouse, 1.0, 2.0);

		assert!(pointers.take_lost(|_| false).is_empty());
		assert_eq!(pointers.get(0x10), Some(id));
	}
}
