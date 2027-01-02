//! NSURLSession で一回の通信を行い、上限までの応答を受け取る。
//!
//! 主な機能
//! - Cookie、認証情報、キャッシュを使わない設定
//! - 転送をたどらずに失敗とする処理
//! - 上限を超えた応答の打ち切り
//!
//! 証明書の検証、プロキシと接続の再利用は OS に任せる。

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, msg_send};
use objc2_foundation::{
	NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSObject, NSObjectProtocol,
	NSOperationQueue, NSString, NSURL, NSURLErrorCancelled, NSURLErrorTimedOut, NSURLRequest,
	NSURLRequestCachePolicy, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
	NSURLSessionDataDelegate, NSURLSessionDataTask, NSURLSessionDelegate,
	NSURLSessionResponseDisposition as Disposition, NSURLSessionTask, NSURLSessionTaskDelegate,
};
use ruvo_host_apple::{callback, callback_or, guarded_class};
use ruvo_platform::{DeviceError, HttpRequest, HttpResponse, ServiceReply};

use crate::{Reply, Stop, post};

/// OS 側の時間切れ（秒）。SDK が指定できる最長の 120 秒より長くし、先に SDK が中止する。
const LIMIT: f64 = 130.0;

/// 受信の途中の応答。
struct Transfer {
	id: u64,
	status: u16,
	headers: Vec<(String, String)>,
	body: Vec<u8>,
	/// 画像の取得。
	binary: bool,
	/// 依頼した宛先が http か。
	plain: bool,
	/// 本文の上限。
	limit: usize,
	/// 途中で打ち切った理由。
	failed: Option<DeviceError>,
}

thread_local! {
	/// 接続を再利用するため、初めて使うときに一つだけ作る。
	static SESSION: OnceCell<Retained<NSURLSession>> = const { OnceCell::new() };
	/// OS が付けた番号ごとの受信の状態。応答はメインキューで受け取る。
	static TRANSFERS: RefCell<BTreeMap<usize, Transfer>> =
		const { RefCell::new(BTreeMap::new()) };
}

guarded_class!(
	/// 通信の経過を受け取る。
	// SAFETY: NSObject の初期化と解放をそのまま使い、状態を持たない。
	#[unsafe(super(NSObject))]
	#[name = "RuvoNetworkDelegate"]
	struct Delegate;

	// SAFETY: 継承した NSObject が各メソッドの所有権とスレッド条件を満たす。
	unsafe impl NSObjectProtocol for Delegate {}

	// SAFETY: 任意実装のメソッドだけを持つプロトコルで、どれも実装しない。
	unsafe impl NSURLSessionDelegate for Delegate {}

	// SAFETY: 引数の型と順序は OS の定義に合わせ、借りた値を呼び出しの外に持ち出さない。
	unsafe impl NSURLSessionTaskDelegate for Delegate {
		/// 認証用のヘッダーを別の宛先に渡さないよう、転送先へは進まない。元の応答で終わる。
		/// 画像の取得はヘッダーを付けないので進む。https の依頼は、http へは進まない。
		#[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
		fn redirected(
			&self,
			_session: &NSURLSession,
			task: &NSURLSessionTask,
			_response: &NSHTTPURLResponse,
			request: &NSURLRequest,
			finish: &DynBlock<dyn Fn(*mut NSURLRequest)>,
		) {
			// 判定に失敗したら進まない。その場合も、下の完了ブロックは呼ぶ。
			let follow = callback(|| {
				let (binary, plain) = TRANSFERS.with_borrow(|all| {
					all.get(&task.taskIdentifier())
						.map_or((false, false), |transfer| (transfer.binary, transfer.plain))
				});
				let allowed = request
					.URL()
					.and_then(|url| url.scheme())
					.map(|scheme| scheme.to_string())
					.is_some_and(|scheme| scheme == "https" || (plain && scheme == "http"));

				binary && allowed
			});

			if follow {
				finish.call((std::ptr::from_ref(request).cast_mut(),));
			} else {
				finish.call((std::ptr::null_mut(),));
			}
		}

		/// 受信が終わったか、続けられなくなった。
		#[unsafe(method(URLSession:task:didCompleteWithError:))]
		fn completed(
			&self,
			_session: &NSURLSession,
			task: &NSURLSessionTask,
			error: Option<&NSError>,
		) {
			let transfer = TRANSFERS.with_borrow_mut(|all| all.remove(&task.taskIdentifier()));

			if let Some(transfer) = transfer {
				let id = transfer.id;
				// 受信の状態は取り出したので、組み立てに失敗しても必ず応答する。
				let reply = callback_or(|| finish(transfer, error), || Err(DeviceError::Io));

				post(id, reply);
			}
		}
	}

	// SAFETY: 引数の型と順序は OS の定義に合わせ、借りた値を呼び出しの外に持ち出さない。
	unsafe impl NSURLSessionDataDelegate for Delegate {
		/// 状態とヘッダーを読む。
		#[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
		fn responded(
			&self,
			_session: &NSURLSession,
			task: &NSURLSessionDataTask,
			response: &NSURLResponse,
			finish: &DynBlock<dyn Fn(Disposition)>,
		) {
			let read = callback(|| {
				TRANSFERS.with_borrow_mut(|all| {
					if let Some(transfer) = all.get_mut(&task.taskIdentifier()) {
						read_head(transfer, response);
					}
				});
				true
			});

			// 読めなければ打ち切る。完了の通知で、依頼に失敗を返す。
			if read {
				finish.call((Disposition::Allow,));
			} else {
				give_up(task.taskIdentifier());
				finish.call((Disposition::Cancel,));
			}
		}

		/// 本文の続きを受け取る。上限を超えたら、残りを読まずに打ち切る。
		#[unsafe(method(URLSession:dataTask:didReceiveData:))]
		fn received(&self, _session: &NSURLSession, task: &NSURLSessionDataTask, data: &NSData) {
			let kept = callback(|| {
				TRANSFERS.with_borrow_mut(|all| {
					all.get_mut(&task.taskIdentifier())
						.is_none_or(|transfer| append(transfer, data))
				})
			});

			if !kept {
				give_up(task.taskIdentifier());
				task.cancel();
			}
		}
	}
);

// SAFETY: 状態を持たず、どのスレッドから参照、解放しても共有する値がない。
unsafe impl Send for Delegate {}
// SAFETY: 同上。受信の状態は、呼び出されるメインスレッドの thread_local に置く。
unsafe impl Sync for Delegate {}

/// 受信を続けられない依頼に失敗の理由を残す。上限超えなど、先に決まった理由は変えない。
fn give_up(task: usize) {
	TRANSFERS.with_borrow_mut(|all| {
		if let Some(transfer) = all.get_mut(&task) {
			transfer.body = Vec::new();
			transfer.failed.get_or_insert(DeviceError::Io);
		}
	});
}

/// 通信を始め、止める手続きを返す。
pub fn start(id: u64, request: &HttpRequest) -> Result<Stop, DeviceError> {
	let binary = request.binary;
	let plain = request.url.starts_with("http://");
	let limit = request.response_limit();
	let request = build(request)?;
	let task = session().dataTaskWithRequest(&request);
	let transfer = Transfer {
		id,
		status: 0,
		headers: Vec::new(),
		body: Vec::new(),
		binary,
		plain,
		limit,
		failed: None,
	};

	TRANSFERS.with_borrow_mut(|all| all.insert(task.taskIdentifier(), transfer));
	task.resume();

	Ok(Box::new(move || {
		TRANSFERS.with_borrow_mut(|all| all.remove(&task.taskIdentifier()));
		task.cancel();
	}))
}

/// 検査済みの内容を OS の形に移す。
fn build(request: &HttpRequest) -> Result<Retained<NSMutableURLRequest>, DeviceError> {
	let url =
		NSURL::URLWithString(&NSString::from_str(&request.url)).ok_or(DeviceError::Invalid)?;
	let result = NSMutableURLRequest::requestWithURL(&url);

	result.setHTTPMethod(&NSString::from_str(&request.method));
	result.setHTTPShouldHandleCookies(false);

	for (name, value) in &request.headers {
		result.setValue_forHTTPHeaderField(
			Some(&NSString::from_str(value)),
			&NSString::from_str(name),
		);
	}

	if let Some(body) = &request.body {
		result.setHTTPBody(Some(&NSData::with_bytes(body)));
	}

	Ok(result)
}

/// 端末に何も残さない設定の窓口を返す。
fn session() -> Retained<NSURLSession> {
	SESSION.with(|session| {
		session
			.get_or_init(|| {
				let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();

				config.setHTTPCookieStorage(None);
				config.setHTTPShouldSetCookies(false);
				config.setURLCredentialStorage(None);
				config.setURLCache(None);
				config.setRequestCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
				config.setTimeoutIntervalForRequest(LIMIT);
				config.setTimeoutIntervalForResource(LIMIT);

				// SAFETY: 状態を持たない NSObject 派生型を new し、返った所有権を移す。
				let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::class(), new] };

				// SAFETY: 代理は窓口が保持する。メインキューを指定し、すべての呼び出しを
				// TRANSFERS と同じスレッドで受ける。
				unsafe {
					NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
						&config,
						Some(ProtocolObject::from_ref(&*delegate)),
						Some(&NSOperationQueue::mainQueue()),
					)
				}
			})
			.clone()
	})
}

/// 状態の番号とヘッダーを写す。文字列でない項目は使わない。
fn read_head(transfer: &mut Transfer, response: &NSURLResponse) {
	let Some(response) = response.downcast_ref::<NSHTTPURLResponse>() else {
		return;
	};
	let (names, values) = response.allHeaderFields().to_vecs();

	transfer.status = u16::try_from(response.statusCode()).unwrap_or(0);
	transfer.headers = names
		.into_iter()
		.zip(values)
		.filter_map(|(name, value)| {
			let name = name.downcast::<NSString>().ok()?;
			let value = value.downcast::<NSString>().ok()?;

			Some((name.to_string(), value.to_string()))
		})
		.collect();
}

/// 上限に収まる間だけ本文に足す。超えたら、受け取った分も捨てる。
fn append(transfer: &mut Transfer, data: &NSData) -> bool {
	if transfer.failed.is_some() || transfer.body.len() + data.length() > transfer.limit {
		transfer.body = Vec::new();
		transfer.failed = Some(DeviceError::TooLarge);
		return false;
	}

	transfer.body.extend(data.to_vec());
	true
}

/// 応答か、固定の種類に直した失敗を返す。
fn finish(transfer: Transfer, error: Option<&NSError>) -> Reply {
	if let Some(error) = transfer.failed {
		return Err(error);
	}

	if let Some(error) = error {
		let code = error.code();

		return Err(if code == NSURLErrorTimedOut {
			DeviceError::Timeout
		} else if code == NSURLErrorCancelled {
			DeviceError::Cancelled
		} else {
			DeviceError::Io
		});
	}

	if transfer.binary {
		return ServiceReply::image(transfer.status, transfer.body);
	}

	HttpResponse::new(transfer.status, transfer.headers, transfer.body).map(ServiceReply::Http)
}
