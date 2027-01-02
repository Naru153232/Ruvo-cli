//! デスクトップのホストが、OS のメモリ不足の知らせを間引くための共通部品。
//!
//! 主な機能
//! - [`crate::Event::MemoryWarning`] を送る間隔の制限

use std::time::{Duration, Instant};

/// メモリ警告を続けて送らない時間。不足が続く間も、作り直しをくり返さないようにする。
pub const MEMORY_WARNING_INTERVAL: Duration = Duration::from_secs(60);

/// 警告を [`MEMORY_WARNING_INTERVAL`] に1回までにする。
#[derive(Debug, Default)]
pub struct MemoryThrottle {
	last: Option<Instant>,
}

impl MemoryThrottle {
	/// `now` の知らせを警告にしてよいかを返す。よいときは、送った時刻として覚える。
	pub fn accept(&mut self, now: Instant) -> bool {
		let recent = self
			.last
			.is_some_and(|last| now.saturating_duration_since(last) < MEMORY_WARNING_INTERVAL);

		if recent {
			return false;
		}

		self.last = Some(now);
		true
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 間隔の中の知らせは捨て、過ぎた後は通す。
	#[test]
	fn accepts_once_per_interval() {
		let start = Instant::now();
		let mut throttle = MemoryThrottle::default();

		assert!(throttle.accept(start));
		assert!(!throttle.accept(start + MEMORY_WARNING_INTERVAL / 2));
		assert!(throttle.accept(start + MEMORY_WARNING_INTERVAL));
		assert!(!throttle.accept(start + MEMORY_WARNING_INTERVAL));
	}
}
