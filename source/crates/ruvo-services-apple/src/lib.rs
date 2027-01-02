//! iOS と macOS の通信、機密情報の保存、生体認証。
//!
//! 主な機能
//! - 依頼の受け付けと中止
//! - OS が任意のスレッドで返す結果の、メインスレッドへの引き渡し
//!
//! 共有画面は UIKit と AppKit で異なるため、各ホストが受け持つ。宛先、本文、秘密の値と
//! OS のエラー文は、ログにも失敗の理由にも出さない。

#![cfg(target_vendor = "apple")]
// 使う機能だけを選ぶので、一つも選ばない構成では受け渡しの処理が余る。
#![cfg_attr(
	not(any(feature = "network", feature = "secrets", feature = "biometrics")),
	allow(dead_code, unused_variables)
)]

#[cfg(feature = "biometrics")]
pub mod biometrics;
#[cfg(feature = "network")]
mod network;
#[cfg(feature = "secrets")]
pub mod secrets;

#[cfg(feature = "picker")]
pub mod files;

mod platform;
mod queue;
pub use queue::Queue;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use dispatch2::DispatchQueue;
use objc2::rc::Weak;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use ruvo_host_apple::callback;
use ruvo_platform::{DeviceError, ServiceReply, ServiceRequest};

/// OS のエラー文は渡さず、固定の種類だけを返す。
pub type Reply = Result<ServiceReply, DeviceError>;

/// OS の処理を止める手続き。結果を受け取ったら、呼ばずに捨てる。
type Stop = Box<dyn FnOnce()>;

/// 結果を待っている依頼。
struct Waiting {
	/// Engine が付けた番号。Engine を作り直すと、同じ番号が別の依頼に使われうる。
	token: u64,
	send: Box<dyn FnOnce(Reply)>,
	stop: Option<Stop>,
}

thread_local! {
	/// アプリの終了まで重ならない番号で依頼を見分ける。メインスレッドだけで使う。
	static WAITING: RefCell<BTreeMap<u64, Waiting>> = const { RefCell::new(BTreeMap::new()) };
	static LAST: Cell<u64> = const { Cell::new(0) };
}

/// 依頼を始める。結果は、この関数から戻った後にメインスレッドで `finish` に渡す。
///
/// 画面は弱参照で借り、閉じた画面や Engine を生かし続けない。
pub fn start<T: MainThreadOnly + Message + 'static>(
	view: &T,
	token: u64,
	request: ServiceRequest,
	finish: fn(&T, u64, Reply),
) -> Result<(), DeviceError> {
	MainThreadMarker::new().ok_or(DeviceError::Unavailable)?;

	let id = LAST.get() + 1;
	let view = Weak::from_retained(&view.retain());
	let send = Box::new(move |reply| {
		if let Some(view) = view.load() {
			finish(&view, token, reply);
		}
	});

	LAST.set(id);

	let stop = begin(id, token, request)?;

	// 結果は必ずメインキューを経由するので、登録より先に届くことはない。
	WAITING.with_borrow_mut(|waiting| waiting.insert(id, Waiting { token, send, stop }));
	Ok(())
}

/// 番号の合う依頼を取り消す。OS が受け付け済みの保存や送信は、取り消せないことがある。
pub fn cancel(token: u64) {
	let stopped = WAITING.with_borrow_mut(|waiting| {
		let id = waiting
			.iter()
			.find_map(|(id, item)| (item.token == token).then_some(*id))?;

		waiting.remove(&id)
	});

	if let Some(stop) = stopped.and_then(|item| item.stop) {
		stop();
	}
}

/// 組み込んだ機能に依頼を渡す。
fn begin(id: u64, token: u64, request: ServiceRequest) -> Result<Option<Stop>, DeviceError> {
	// 接続は画面を見分けるために、Engine の番号を使う。
	#[cfg(not(feature = "websocket"))]
	let _ = token;

	match request {
		#[cfg(feature = "websocket")]
		ServiceRequest::Socket(op) => {
			ruvo_websocket::start(token, op, move |reply| post(id, reply))?;
			Ok(Some(Box::new(move || ruvo_websocket::cancel(token))))
		}
		#[cfg(feature = "network")]
		ServiceRequest::Http(request) => network::start(id, &request).map(Some),
		#[cfg(feature = "secrets")]
		ServiceRequest::Secret(op) => secrets::start(id, op).map(|()| None),
		#[cfg(feature = "biometrics")]
		ServiceRequest::Authenticate(reason) => biometrics::start(id, &reason).map(Some),
		_ => Err(DeviceError::Unavailable),
	}
}

/// 任意のスレッドから結果を渡す。Engine の処理中には届かない。
fn post(id: u64, reply: Reply) {
	DispatchQueue::main().exec_async(move || {
		callback(|| {
			// 取り出してから呼び、呼び出し先が次の依頼を始められるようにする。
			let item = WAITING.with_borrow_mut(|waiting| waiting.remove(&id));

			if let Some(item) = item {
				(item.send)(reply);
			}
		});
	});
}
