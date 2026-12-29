//! 画面に触れている指と pointerId の対応を担当する。
//!
//! 主な機能
//! - 触れてから離れるまで変わらない番号の割り当て
//! - 画面の切り替えなどで取り残された指の回収
//!
//! UITouch は 1 本の指が触れている間だけ同じオブジェクトになり、離れると再利用される。
//! そのためアドレスは識別にだけ使い、参照はしない。番号は再利用しない。

/// 触れている指の一覧。同時に触れる本数は少ないため、線形に探す。
#[derive(Debug, Default)]
pub struct Pointers {
	active: Vec<(usize, u32)>,
	last_id: u32,
}

impl Pointers {
	/// 触れ始めた指に新しい番号を割り当てる。
	pub fn begin(&mut self, touch: usize) -> u32 {
		self.active.retain(|(key, _)| *key != touch);
		// 0 は「指定なし」と紛らわしいので使わない。
		self.last_id = self.last_id.checked_add(1).unwrap_or(1);
		self.active.push((touch, self.last_id));
		self.last_id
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
			.map(|(_, id)| *id)
	}

	/// 離れた指の番号を返し、対応を消す。
	pub fn end(&mut self, touch: usize) -> Option<u32> {
		let index = self.active.iter().position(|(key, _)| *key == touch)?;

		Some(self.active.swap_remove(index).1)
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
}
