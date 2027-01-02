//! 画面に出す画素の領域を、OS が手放した後にだけ使い回す。
//!
//! 主な機能
//! - 画像 1 枚が使う領域の所有と、最後の参照がなくなったときの回収
//! - 空いた領域の枚数と、使われないまま残る期間の制限
//! - メモリを空けるときの破棄

use std::sync::{Mutex, MutexGuard, PoisonError};

/// 空いたまま持つ領域の上限。下の面、動いている面、ガラスより手前の面の 1 枚ずつに足りる。
const MAX_FREE: usize = 3;
/// 大きな外部ディスプレイやプレビューのために、枚数とは別に空き領域の合計も制限する。
const MAX_FREE_BYTES: usize = 48 * 1024 * 1024;

/// 空いた領域を残す間に、ほかの領域を使ってよい回数。越えたら要らなくなったとみなす。
const MAX_IDLE: u8 = 4;

/// 空いた領域。画像の解放は OS のどのスレッドでも起こるので、ロックで守る。
static POOL: Mutex<Pool> = Mutex::new(Pool {
	free: Vec::new(),
	generation: 0,
});

/// 空いた領域 1 枚。
struct Free {
	pixels: Vec<u8>,
	/// 戻ってきてから、ほかの領域が使われた回数。
	idle: u8,
}

/// 空いた領域の置き場。表示中や描画中の領域は、ここから一切たどれない。
struct Pool {
	/// 戻ってきた順に並べる。
	free: Vec<Free>,
	/// [`clear`] のたびに変える。それより前に貸した領域は、戻ってきても残さない。
	generation: u64,
}

impl Pool {
	/// `len` バイトの空きを取り出す。なければ、残っている中で最も古い 1 枚を手放す。
	///
	/// 大きさが変わり続ける間も、前の大きさの領域がたまらない。
	fn take(&mut self, len: usize) -> Option<Vec<u8>> {
		let found = self.free.iter().rposition(|free| free.pixels.len() == len);
		let taken = found.map(|index| self.free.remove(index).pixels);

		if taken.is_none() && !self.free.is_empty() {
			self.free.remove(0);
		}

		for free in &mut self.free {
			free.idle += 1;
		}

		self.free.retain(|free| free.idle < MAX_IDLE);
		taken
	}

	/// 使い終えた領域を受け取る。上限を越えた分は、古いものから手放す。
	fn give(&mut self, pixels: Vec<u8>, generation: u64) {
		if generation != self.generation || pixels.capacity() > MAX_FREE_BYTES {
			return;
		}

		let mut used: usize = self.free.iter().map(|slot| slot.pixels.capacity()).sum();

		while self.free.len() >= MAX_FREE || used + pixels.capacity() > MAX_FREE_BYTES {
			used -= self.free.remove(0).pixels.capacity();
		}

		if self.free.try_reserve(1).is_ok() {
			self.free.push(Free { pixels, idle: 0 });
		}
	}
}

/// 置き場を借りる。別のスレッドが panic した後も、OS の解放の通知の中で panic しない。
fn pool() -> MutexGuard<'static, Pool> {
	POOL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 空いた領域をすべて手放す。表示中の領域も、次に空いたときに残さず手放す。
pub(crate) fn clear() {
	let mut pool = pool();

	pool.free = Vec::new();
	pool.generation = pool.generation.wrapping_add(1);
}

/// 画面 1 枚分の画素。手放すと置き場に戻る。
///
/// 書き込めるのは、単独で所有している間だけ。[`std::sync::Arc`] に入れて OS や描画器と共有した後は
/// 読み取り専用になり、全員が参照を手放すまで置き場に戻らない。
pub(crate) struct Surface {
	pixels: Vec<u8>,
	generation: u64,
}

impl Surface {
	/// `len` バイトの領域を用意する。使い回した場合は前の画素が残るので、全体を描くこと。
	/// メモリが足りなければ `None`。
	pub(crate) fn new(len: usize) -> Option<Self> {
		let (taken, generation) = {
			let mut pool = pool();

			(pool.take(len), pool.generation)
		};
		let pixels = match taken {
			Some(pixels) => pixels,
			None => {
				let mut pixels = Vec::new();

				pixels.try_reserve_exact(len).ok()?;
				pixels.resize(len, 0);
				pixels
			}
		};

		Some(Self { pixels, generation })
	}

	/// 描くために借りる。
	pub(crate) fn pixels_mut(&mut self) -> &mut [u8] {
		&mut self.pixels
	}

	/// 描き終えた画素。
	pub(crate) fn pixels(&self) -> &[u8] {
		&self.pixels
	}
}

impl Drop for Surface {
	/// 領域を置き場に戻す。
	fn drop(&mut self) {
		pool().give(std::mem::take(&mut self.pixels), self.generation);
	}
}
