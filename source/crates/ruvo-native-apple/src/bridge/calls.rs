//! Swift に渡した依頼はホストごとに管理し、画面の破棄後に返った結果は捨てる。

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::rc::{Rc, Weak};

use objc2::MainThreadMarker;
use ruvo_platform::{DeviceError, NativeCall};

use super::{Reply, done, library};

/// 個々のホストで一つだけ所有する。開始前と結果待ちの依頼からは弱参照だけを持つ。
#[derive(Default)]
pub struct NativeCalls;

/// Swift の番号ごとに、Engine の依頼と結果の渡し先を控える。
struct Waiting {
	owner: Weak<NativeCalls>,
	token: u64,
	send: Box<dyn FnOnce(Reply)>,
	stop: unsafe extern "C" fn(u64),
}

thread_local! {
	/// 画面を作り直しても通し番号は戻さない。メインスレッドだけで使う。
	static WAITING: RefCell<BTreeMap<u64, Waiting>> = const { RefCell::new(BTreeMap::new()) };
	static LAST: Cell<u64> = const { Cell::new(0) };
}

impl NativeCalls {
	/// 結果をメインキューから受け取る前に、同じライブラリの中止処理と一緒に登録する。
	fn remember(
		self: &Rc<Self>,
		token: u64,
		stop: unsafe extern "C" fn(u64),
		send: impl FnOnce(Reply) + 'static,
	) -> u64 {
		let id = LAST.get() + 1;
		let item = Waiting {
			owner: Rc::downgrade(self),
			token,
			send: Box::new(send),
			stop,
		};

		LAST.set(id);
		WAITING.with_borrow_mut(|waiting| waiting.insert(id, item));
		id
	}

	/// 依頼を始める。結果は、この関数から戻った後にメインスレッドで渡す。
	pub fn start(
		self: Rc<Self>,
		token: u64,
		call: NativeCall,
		send: impl FnOnce(Reply) + 'static,
	) -> Result<(), DeviceError> {
		MainThreadMarker::new().ok_or(DeviceError::Unavailable)?;

		let library = library().ok_or(DeviceError::Unavailable)?;
		let text = |value: String| CString::new(value).map_err(|_| DeviceError::Invalid);
		let (module, method, args) = (text(call.module)?, text(call.method)?, text(call.args)?);
		let id = self.remember(token, library.cancel, send);

		// SAFETY: 文字列は呼び出しの間だけ有効で、Swift は戻る前に複製する。
		unsafe { (library.start)(id, module.as_ptr(), method.as_ptr(), args.as_ptr(), done) };
		Ok(())
	}
}

/// 取り出してから呼び、呼び出し先が次の依頼を始められるようにする。
pub(super) fn finish(id: u64, reply: Reply) {
	let item = WAITING.with_borrow_mut(|waiting| waiting.remove(&id));

	if let Some(item) = item {
		(item.send)(reply);
	}
}

/// Swift に中止を伝える。待機表を借りたまま中止やコールバックの解放をしない。
fn stop(id: u64, item: Waiting) {
	// SAFETY: 依頼を開始したメインスレッドで、閉じない同一ライブラリに番号だけを返す。
	unsafe { (item.stop)(id) };
}

/// Engine が中止した一件だけを取り下げる。確定した購入や保存は戻らないことがある。
pub fn cancel(token: u64) {
	let stopped = WAITING.with_borrow_mut(|waiting| {
		let id = waiting
			.iter()
			.find_map(|(id, item)| (item.token == token).then_some(*id))?;

		waiting.remove_entry(&id)
	});

	if let Some((id, item)) = stopped {
		stop(id, item);
	}
}

impl Drop for NativeCalls {
	/// 最後の参照がなくなった画面の分を一度に外す。中止処理が再入しても新しい依頼は残す。
	fn drop(&mut self) {
		let stopped = WAITING.with_borrow_mut(|waiting| {
			// 弱参照がある限り割り当ては再利用されない。値を読まず、所有者の同一性だけ比べる。
			let ids: Vec<_> = waiting
				.iter()
				.filter_map(|(&id, item)| std::ptr::eq(item.owner.as_ptr(), self).then_some(id))
				.collect();

			ids.into_iter()
				.filter_map(|id| waiting.remove_entry(&id))
				.collect::<Vec<_>>()
		});

		for (id, item) in stopped {
			stop(id, item);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	thread_local! {
		static STOPS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
		static REENTER: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
	}

	/// Swift の代わりに中止を記録し、必要なら同じスレッドから依頼を入れ直す。
	extern "C" fn stopped(id: u64) {
		STOPS.with_borrow_mut(|log| log.push(id));

		if let Some(action) = REENTER.take() {
			action();
		}
	}

	/// 一時的な退避と破棄を区別し、別画面と完了済みの処理を取り消さない。
	#[test]
	fn stops_only_pending_calls_from_the_disposed_host() {
		let first = Rc::new(NativeCalls);
		let other = Rc::new(NativeCalls);
		let queued = Rc::downgrade(&first);
		let replies = Rc::new(Cell::new(0));
		let receive = || {
			let replies = replies.clone();

			move |_| replies.set(replies.get() + 1)
		};
		let done = first.remember(1, stopped, receive());
		let pending = first.remember(2, stopped, receive());
		let active = other.remember(3, stopped, receive());

		drop(queued.upgrade());
		assert!(STOPS.take().is_empty());
		finish(done, Err(DeviceError::Denied));
		drop(first);
		assert!(queued.upgrade().is_none());
		assert_eq!(STOPS.take(), [pending]);

		finish(pending, Err(DeviceError::Cancelled));
		finish(active, Err(DeviceError::Denied));
		finish(active, Err(DeviceError::Denied));
		drop(other);
		assert_eq!(replies.get(), 2);
		assert!(STOPS.take().is_empty());
	}

	/// 中止が重なっても一度だけ取り下げ、Swift の遅い結果は届けない。
	#[test]
	fn explicit_cancel_then_dispose_is_idempotent() {
		let owner = Rc::new(NativeCalls);
		let id = owner.remember(42, stopped, |_| panic!("中止後の返答"));

		cancel(42);
		cancel(42);
		drop(owner);
		finish(id, Err(DeviceError::Cancelled));
		assert_eq!(STOPS.take(), [id]);
	}

	/// 中止処理が古い結果を直ちに返し、同じ場所に次のホストを作る場合も混同しない。
	#[test]
	fn synchronous_shutdown_detaches_old_calls_before_reentry() {
		let old = Rc::new(NativeCalls);
		let first = old.remember(7, stopped, |_| {});
		let second = old.remember(8, stopped, |_| {});
		let host = Rc::new(RefCell::new(Some(old)));
		let reserved = Rc::new(Cell::new(None));
		let returned = Rc::new(Cell::new(false));

		REENTER.set(Some(Box::new({
			let host = host.clone();
			let reserved = reserved.clone();
			let returned = returned.clone();

			move || {
				if !WAITING.with(|table| table.try_borrow().is_ok_and(|table| table.is_empty())) {
					return;
				}

				cancel(8);
				finish(second, Err(DeviceError::Cancelled));
				let next = Rc::new(NativeCalls);
				let id = next.remember(7, stopped, move |_| returned.set(true));

				reserved.set(Some(id));
				host.replace(Some(next));
			}
		})));

		host.take();
		assert_eq!(STOPS.take(), [first, second]);
		let next = reserved.get().unwrap();

		assert_ne!(next, first);
		finish(first, Err(DeviceError::Cancelled));
		finish(next, Err(DeviceError::Denied));
		assert!(returned.get());
		host.take();
		assert!(STOPS.take().is_empty());
	}
}
