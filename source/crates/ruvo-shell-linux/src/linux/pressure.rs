//! メモリの不足をカーネルのファイルで定期的に調べ、画面のスレッドに知らせる。
//!
//! 主な機能
//! - `/proc/pressure/memory` の確認。読めないカーネルでは `/proc/meminfo` の空き容量の確認
//! - 知らせの間引きと、終了時のスレッドの停止

use std::fs;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ruvo_platform::MemoryThrottle;
use winit::event_loop::EventLoopProxy;

use super::Signal;

/// 調べる間隔。
const INTERVAL: Duration = Duration::from_secs(30);
/// 直近 60 秒のうち、メモリ待ちで止まる処理があった時間の割合がこれ以上なら不足とする。
const STALL_PERCENT: f64 = 10.0;

/// 動いている監視。手放すと、スレッドを止めて終わりを待つ。
pub struct Monitor {
	/// 手放すと、待っているスレッドが起きて終わる。
	stop: Option<Sender<()>>,
	thread: Option<JoinHandle<()>>,
}

impl Drop for Monitor {
	/// 送り口を閉じてから、スレッドの終わりを待つ。
	fn drop(&mut self) {
		self.stop.take();

		if let Some(thread) = self.thread.take() {
			let _ = thread.join();
		}
	}
}

/// 監視を始める。
pub fn watch(proxy: EventLoopProxy<Signal>) -> Monitor {
	let (stop, stopped) = mpsc::channel();
	let thread = thread::Builder::new().spawn(move || {
		let mut throttle = MemoryThrottle::default();

		while stopped.recv_timeout(INTERVAL) == Err(RecvTimeoutError::Timeout) {
			if !is_short() || !throttle.accept(Instant::now()) {
				continue;
			}

			// 画面のスレッドが終わっていれば、監視も終える。
			if proxy.send_event(Signal::MemoryWarning).is_err() {
				break;
			}
		}
	});

	Monitor {
		stop: Some(stop),
		thread: thread.ok(),
	}
}

/// メモリが足りないかを返す。どちらのファイルも読めなければ false。
fn is_short() -> bool {
	let stalled = fs::read_to_string("/proc/pressure/memory")
		.ok()
		.and_then(|text| parse_pressure(&text));

	if let Some(percent) = stalled {
		return percent >= STALL_PERCENT;
	}

	fs::read_to_string("/proc/meminfo").is_ok_and(|text| is_low_available(&text))
}

/// PSI の `some` の行から、直近 60 秒の割合を取り出す。
fn parse_pressure(text: &str) -> Option<f64> {
	let line = text.lines().find(|line| line.starts_with("some "))?;
	let value = line
		.split_whitespace()
		.find_map(|field| field.strip_prefix("avg60="))?;

	value.parse().ok()
}

/// 使える容量が全体の 10% を下回るかを返す。項目がなければ false。
fn is_low_available(text: &str) -> bool {
	let read = |name: &str| {
		text.lines()
			.find_map(|line| line.strip_prefix(name))
			.and_then(|rest| rest.split_whitespace().next())
			.and_then(|number| number.parse::<u64>().ok())
	};
	let (Some(total), Some(available)) = (read("MemTotal:"), read("MemAvailable:")) else {
		return false;
	};

	available < total / 10
}

#[cfg(test)]
mod tests {
	use super::*;

	/// `some` の行の avg60 を読む。
	#[test]
	fn reads_some_pressure() {
		let text = "some avg10=1.00 avg60=12.50 avg300=0.00 total=1\n\
			full avg10=0.00 avg60=3.00 avg300=0.00 total=0\n";

		assert_eq!(parse_pressure(text), Some(12.5));
		assert_eq!(parse_pressure(""), None);
	}

	/// 空きが 10% 未満のときだけ不足とする。
	#[test]
	fn detects_low_available_memory() {
		assert!(is_low_available("MemTotal: 1000 kB\nMemAvailable: 99 kB\n"));
		assert!(!is_low_available(
			"MemTotal: 1000 kB\nMemAvailable: 100 kB\n"
		));
		assert!(!is_low_available("MemTotal: 1000 kB\n"));
	}
}
