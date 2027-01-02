//! 配布版では何も記録しない。呼ぶ側を同じに書くための空の関数。

/// 何も持たない。
pub(super) struct Scope;

pub(super) fn origin(_started: std::time::Instant) {}

pub(super) fn button_operation() -> u32 {
	0
}

pub(super) fn mark_for(_operation: u32, _step: &str) {}

pub(super) fn mark_all(_operations: &[u32], _step: &str) {}

pub(super) fn operations() -> Vec<u32> {
	Vec::new()
}

pub(super) fn mark(_step: &str) {}

pub(super) fn cause(_operation: u32) -> Scope {
	Scope
}

pub(super) fn frame() -> Scope {
	Scope
}

pub(super) fn request_frame() {}
