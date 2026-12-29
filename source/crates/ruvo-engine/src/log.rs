//! 開発者向けの記録を、ホストと開発サーバーに出す。

use ruvo_platform::{JsEngine, LogLevel, Platform, TextSystem, Time};
use ruvo_protocol::EngineMessage;

use crate::Engine;

/// 1つの区間に、開発サーバーへ送る記録の数の上限。
const MAX_LOGS: u32 = 500;
/// 数え直すまでの時間(ミリ秒)。
const PERIOD: Time = 1000.0;

/// 記録が続いても、更新の返事と他の端末の表示を遅らせないように数を限る。
#[derive(Default)]
pub struct LogLimit {
	start: Time,
	count: u32,
}

impl LogLimit {
	/// 1件を数え、この区間の何件目かを返す。
	fn count(&mut self, now: Time) -> u32 {
		if now - self.start >= PERIOD {
			*self = Self {
				start: now,
				count: 0,
			};
		}

		self.count = self.count.saturating_add(1);
		self.count
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// ホストの記録と開発サーバーの両方に出す。
	pub(crate) fn log(&mut self, level: LogLevel, message: &str) {
		self.platform.log(level, message);
		self.forward_log(level, message);
	}

	/// 開発サーバーだけに送る。上限を超えた分は、省略したことを1回だけ知らせて捨てる。
	pub(crate) fn forward_log(&mut self, level: LogLevel, message: &str) {
		let now = self.platform.now();
		let count = self.log_limit.count(now);
		let (level, message) = match count {
			..=MAX_LOGS => (level, message),
			_ if count == MAX_LOGS + 1 => (LogLevel::Warn, "Too many logs; some were omitted"),
			_ => return,
		};

		self.platform.send(EngineMessage::Log {
			level,
			message: message.to_owned(),
		});
	}
}
