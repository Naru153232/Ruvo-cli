//! 開発版で、メニューの選択から画面の移動までの順序と時刻を記録する。
//!
//! Rust と JS の行は、どちらもここで同じ単調時計の時刻を付ける。操作の番号はメニューの依頼の
//! 番号で、後から届く完了の処理は自分の番号を持つ。描画は、操作が頼んだ次の1回だけを記録する。

use std::cell::{Cell, RefCell};
use std::time::Instant;

thread_local! {
	/// 時刻の起点。
	static ORIGIN: Cell<Option<Instant>> = const { Cell::new(None) };
	/// いま実行中の処理を起こした操作。
	static ACTIVE: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
	/// いまの処理が頼む描画を、操作の続きとして数えるか。
	static CAUSE: Cell<bool> = const { Cell::new(false) };
	/// 次の描画を頼んだ操作。
	static FRAME: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
	/// ダイアログでないボタンのメニューに最後に付けた番号。
	static BUTTON: Cell<u32> = const { Cell::new(1 << 31) };
}

/// 抜けるときに、前の操作に戻す。
pub(super) struct Scope {
	operations: Vec<u32>,
	cause: bool,
}

impl Drop for Scope {
	/// 前の状態に戻す。
	fn drop(&mut self) {
		ACTIVE.set(std::mem::take(&mut self.operations));
		CAUSE.set(self.cause);
	}
}

/// 起点からの時間(ミリ秒)。
fn now() -> f64 {
	let origin = ORIGIN.get().unwrap_or_else(|| {
		let now = Instant::now();

		ORIGIN.set(Some(now));
		now
	});

	origin.elapsed().as_secs_f64() * 1000.0
}

/// SDK が出す行に時刻を付ける。
fn script_line(line: &str) {
	eprintln!("[timing] at={:.1} {line}", now());
}

/// 起点を覚え、SDK が同じ時計で記録できるようにする。JS の実行環境を作る前に呼ぶ。
pub(super) fn origin(started: Instant) {
	ORIGIN.set(Some(started));
	ruvo_host_apple::set_trace(script_line);
}

/// ダイアログでないメニューの番号を作る。
pub(super) fn button_operation() -> u32 {
	let next = BUTTON.get().wrapping_add(1);

	BUTTON.set(next);
	next
}

/// 指定した操作の段階を記録する。
pub(super) fn mark_for(operation: u32, step: &str) {
	eprintln!("[timing] at={:.1} op={operation} {step}", now());
}

/// 覚えておいた操作の段階を記録する。
pub(super) fn mark_all(operations: &[u32], step: &str) {
	for operation in operations {
		mark_for(*operation, step);
	}
}

/// いまの処理を起こした操作。後から届く完了の処理が覚えておく。
pub(super) fn operations() -> Vec<u32> {
	ACTIVE.with_borrow(Vec::clone)
}

/// いまの処理を起こした操作の段階を記録する。操作と関係ない処理では何もしない。
pub(super) fn mark(step: &str) {
	ACTIVE.with_borrow(|operations| mark_all(operations, step));
}

/// 操作の続きの処理を始める。ここで頼む描画も記録する。
pub(super) fn cause(operation: u32) -> Scope {
	Scope {
		operations: ACTIVE.replace(vec![operation]),
		cause: CAUSE.replace(true),
	}
}

/// 描画を始める。操作が頼んだ描画でなければ何も記録せず、続きの描画は数えない。
pub(super) fn frame() -> Scope {
	Scope {
		operations: ACTIVE.replace(FRAME.take()),
		cause: CAUSE.replace(false),
	}
}

/// 描画の依頼を、いまの操作に結び付ける。
pub(super) fn request_frame() {
	if !CAUSE.get() {
		return;
	}

	ACTIVE.with_borrow(|operations| {
		FRAME.with_borrow_mut(|frame| {
			for operation in operations {
				if !frame.contains(operation) {
					frame.push(*operation);
					mark_for(*operation, "request_frame");
				}
			}
		});
	});
}
