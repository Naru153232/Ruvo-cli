//! OS のメモリ不足の知らせを受け取り、作り直せるものを手放す。
//!
//! 主な機能
//! - `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` の warning と critical の監視
//! - 知らせの間引きと、終了時の監視の取り消し

use std::cell::RefCell;
use std::time::Instant;

use block2::RcBlock;
use dispatch2::{
	_dispatch_source_type_memorypressure, DispatchObject, DispatchQueue, DispatchRetained,
	DispatchSource, dispatch_source_memorypressure_flags_t,
};
use objc2::Message;
use objc2::rc::Weak;
use ruvo_platform::MemoryThrottle;

use super::view::HostView;

/// 動いている監視。手放すと取り消す。
pub struct Monitor(DispatchRetained<DispatchSource>);

impl Drop for Monitor {
	/// 以後の知らせを止める。block が持つビューへの弱い参照も、ここで手放される。
	fn drop(&mut self) {
		self.0.cancel();
	}
}

/// メインキューで監視を始める。
pub fn watch(view: &HostView) -> Monitor {
	let view = Weak::from_retained(&view.retain());
	let throttle = RefCell::new(MemoryThrottle::default());
	let handler = RcBlock::new(move || {
		ruvo_host_apple::callback(|| {
			if !throttle.borrow_mut().accept(Instant::now()) {
				return;
			}

			if let Some(view) = view.load() {
				view.release_memory();
			}
		});
	});
	let mask = dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_WARN.0
		| dispatch_source_memorypressure_flags_t::DISPATCH_MEMORYPRESSURE_CRITICAL.0;
	// SAFETY: 種類は libdispatch が公開する静的な値で、書き換えない。この種類の handle は 0 と
	// 決まっている。block を実行するメインキューは、プロセスの終了まで有効である。
	let source = unsafe {
		DispatchSource::new(
			(&raw const _dispatch_source_type_memorypressure).cast_mut(),
			0,
			mask as usize,
			Some(DispatchQueue::main()),
		)
	};

	// SAFETY: block はメインキューだけで実行されるので、メインスレッド専用の値を持ってよい。
	// libdispatch は block を複製して持ち、取り消した後に手放す。作成と取り消しもメインスレッドで行う。
	unsafe { source.set_event_handler_with_block(RcBlock::as_ptr(&handler)) };
	source.resume();

	Monitor(source)
}
