//! 指の動きから画面への反映までを、1つの時計で記録する。
//!
//! 環境変数 `RUVO_PAN_TRACE` を設定して起動したときだけ出す。時刻は `CACurrentMediaTime` の秒で、
//! `UITouch` と `CADisplayLink` の時刻と同じ時計である。

use std::fmt::Arguments;
use std::sync::OnceLock;

use objc2_quartz_core::CACurrentMediaTime;

/// 記録するかを返す。環境変数は最初の1回だけ読む。
pub(super) fn enabled() -> bool {
	static ENABLED: OnceLock<bool> = OnceLock::new();

	*ENABLED.get_or_init(|| std::env::var_os("RUVO_PAN_TRACE").is_some())
}

/// 今の時刻を秒で返す。
pub(super) fn now() -> f64 {
	CACurrentMediaTime()
}

/// `since` からの時間をミリ秒で返す。
pub(super) fn millis(since: f64) -> f64 {
	(now() - since) * 1000.0
}

/// 今の時刻を付けて1行出す。呼び出し元は [`enabled`] を確かめる。
pub(super) fn log(line: Arguments<'_>) {
	eprintln!("[pan] {:.6} {line}", now());
}
