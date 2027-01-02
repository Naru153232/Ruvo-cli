//! QuickJS が確保できる量と、同期処理がホストを待たせる時間を制限する。

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rquickjs::Runtime;

const MIB: usize = 1024 * 1024;

/// ホストが起動時に選ぶ上限。配布用の事前評価にも同じ値を使う。
#[derive(Clone, Copy, Debug)]
pub struct Limits {
	/// QuickJS が管理する確保量。描画器やホスト側の領域は含まない。
	pub memory_bytes: usize,
	/// 評価または呼び出しと、そこから続く Promise 全体に割り当てる時間。
	pub timeout: Duration,
}

impl Limits {
	/// 開発中は編集後の復旧を早めるが、最適化していないホストと遅い端末の最初の描画は待つ。
	pub fn development() -> Self {
		Self {
			memory_bytes: 512 * MIB,
			timeout: Duration::from_secs(10),
		}
	}

	/// 配布用の起動では大きいスクリプトをまとめて評価するため、長めに待つ。
	pub fn packaged() -> Self {
		Self {
			timeout: Duration::from_secs(30),
			..Self::development()
		}
	}

	/// Android のヒープの目安 (MiB) が既定値より小さければ、その範囲に収める。0 以下は不明を表す。
	/// JS の確保量は Java のヒープの外なので、小さい端末でも起動と通信に要る量は残す。
	pub fn with_memory_class(mut self, mebibytes: i32) -> Self {
		if let Some(class) = usize::try_from(mebibytes).ok().filter(|&class| class > 0) {
			let bytes = class.saturating_mul(MIB).max(128 * MIB);

			self.memory_bytes = self.memory_bytes.min(bytes);
		}

		self
	}

	/// 物理メモリの 4 分の 1 を目安にする。取得できないときは既定値を保つ。
	pub fn with_physical_memory(mut self, bytes: Option<u64>) -> Self {
		if let Some(bytes) = bytes.filter(|&bytes| bytes > 0) {
			self.memory_bytes = (bytes / 4).clamp(128 * MIB as u64, 1024 * MIB as u64) as usize;
		}

		self
	}

	/// 0 は QuickJS では無制限になる。初期化の余地も確保し、最初の GC は早めに行う。
	pub(super) fn install(self, runtime: &Runtime) -> Timer {
		let bytes = self.memory_bytes.clamp(MIB, 1024 * MIB);

		runtime.set_memory_limit(bytes);
		// 次回以降のしきい値は QuickJS が回収直後の確保量に合わせて更新する。
		runtime.set_gc_threshold((bytes / 8).min(8 * MIB));
		Timer::install(runtime, self.timeout)
	}
}

/// 確認の間がこれより空いたら、端末の休止やアプリの一時停止とみなし、超えた分を数えない。
const MAX_GAP: Duration = Duration::from_secs(1);

/// JS が動いた時間。
struct Clock {
	last: Instant,
	spent: Duration,
}

/// 割り込みと共有するのは動いた時間だけ。JS が動く間はロックを保持しない。
pub(super) struct Timer {
	clock: Arc<Mutex<Clock>>,
	timeout: Duration,
}

/// 前の確認からの時間を足し、制限時間を超えたかを返す。
fn advance(clock: &Mutex<Clock>, timeout: Duration) -> bool {
	let mut clock = clock.lock().unwrap_or_else(PoisonError::into_inner);
	let now = Instant::now();

	let elapsed = now.duration_since(clock.last).min(MAX_GAP);

	clock.spent += elapsed;
	clock.last = now;
	clock.spent >= timeout
}

impl Timer {
	/// 実行環境ごとに一度だけ登録する。別のスレッドで準備した場合も時計を共有できる。
	fn install(runtime: &Runtime, timeout: Duration) -> Self {
		let clock = Arc::new(Mutex::new(Clock {
			last: Instant::now(),
			spent: Duration::ZERO,
		}));
		let shared = clock.clone();

		runtime.set_interrupt_handler(Some(Box::new(move || advance(&shared, timeout))));
		Self { clock, timeout }
	}

	/// ホスト側での待機や、準備したスレッドからの受け渡しにかかった時間は数えない。
	pub(super) fn begin(&self) {
		let mut clock = self.clock.lock().unwrap_or_else(PoisonError::into_inner);

		clock.last = Instant::now();
		clock.spent = Duration::ZERO;
	}

	/// 今回の呼び出しが制限時間を超えたかを返す。
	pub(super) fn expired(&self) -> bool {
		advance(&self.clock, self.timeout)
	}
}
