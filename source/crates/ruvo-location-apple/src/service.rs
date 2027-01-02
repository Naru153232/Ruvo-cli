//! Core Location を呼び出し、応答を依頼した画面へ返す。

use std::cell::{Cell, OnceCell, RefCell};

use dispatch2::DispatchQueue;
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_location::{
	CLAuthorizationStatus, CLError, CLLocation, CLLocationManager, CLLocationManagerDelegate,
	kCLLocationAccuracyReduced,
};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use ruvo_host_apple::{callback, callback_or, guarded_class};
use ruvo_platform::{DeviceError, LocationFix, LocationPermission};

use crate::flow::{Flow, Step};

/// OS のエラー文は渡さず、固定の種類だけを返す。
type Reply = Result<LocationFix, DeviceError>;

/// 応答の届け先。一度だけ呼ぶ。
type Receiver = Box<dyn FnOnce(Reply)>;

/// 許可画面に出す目的の説明。Info.plist になければ OS は要求を無視するので、非対応とみなす。
const PURPOSE: &str = if cfg!(target_os = "macos") {
	"NSLocationUsageDescription"
} else {
	"NSLocationWhenInUseUsageDescription"
};

guarded_class!(
	/// 測位と許可の変化を受け取る。
	// SAFETY: NSObject の初期化と解放をそのまま使い、状態を持たない。CLLocationManager は
	// 作成したスレッドの実行ループで代理を呼ぶので、メインスレッド以外では動かない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[name = "RuvoLocationDelegate"]
	struct Delegate;

	// SAFETY: 継承した NSObject が各メソッドの所有権とスレッド条件を満たす。
	unsafe impl NSObjectProtocol for Delegate {}

	// SAFETY: 引数の型と順序は OS の定義に合わせ、借りた値を呼び出しの外に持ち出さない。
	unsafe impl CLLocationManagerDelegate for Delegate {
		/// 許可の回答か、設定での変更を受け取る。準備ができたときにも一度呼ばれる。
		#[unsafe(method(locationManagerDidChangeAuthorization:))]
		fn permission_changed(&self, manager: &CLLocationManager) {
			answering(|| {
				let permission = status(manager);
				let step = FLOW.with_borrow_mut(|flow| flow.permission_changed(permission));

				run(manager, step);
			});
		}

		/// 測位の結果を受け取る。複数あれば最後が最も新しい。
		#[unsafe(method(locationManager:didUpdateLocations:))]
		fn located(&self, _manager: &CLLocationManager, locations: &NSArray<CLLocation>) {
			let fix = locations.lastObject().ok_or(DeviceError::Unavailable);
			finish(|| fix.and_then(|location| read(&location)));
		}

		/// 測位できなかった理由を受け取る。
		#[unsafe(method(locationManager:didFailWithError:))]
		fn failed(&self, _manager: &CLLocationManager, error: &NSError) {
			let error = reason(CLError(error.code()));
			finish(|| Err(error));
		}
	}
);

/// 測位の窓口と代理。代理は弱く参照されるので、一緒に所有する。
struct Service {
	manager: Retained<CLLocationManager>,
	_delegate: Retained<Delegate>,
}

thread_local! {
	/// 初めて使うときに一つだけ作る。応答の途中で破棄しないよう、アプリの終了まで残す。
	static SERVICE: OnceCell<Service> = const { OnceCell::new() };
	static FLOW: RefCell<Flow> = const { RefCell::new(Flow::new()) };
	/// 今の依頼の届け先。依頼が終わるか中止されたら捨てる。
	static REPLY: Cell<Option<Receiver>> = const { Cell::new(None) };
}

/// 目的の説明を持つアプリの、メインスレッドでだけ使える。許可は求めない。
pub fn available() -> bool {
	MainThreadMarker::new().is_some() && {
		let bundle = NSBundle::mainBundle();

		bundle.bundleIdentifier().is_some()
			&& bundle
				.objectForInfoDictionaryKey(&NSString::from_str(PURPOSE))
				.is_some()
	}
}

/// 測位も許可画面の表示もせず、今の許可状態を返す。
pub fn permission() -> Result<LocationPermission, DeviceError> {
	let mtm = ready()?;

	Ok(status(&manager(mtm)))
}

/// 位置を一度だけ求める。結果は、この関数から戻った後にメインスレッドで `finish` に渡す。
///
/// 画面は弱参照で借り、閉じた画面や Engine を生かし続けない。許可画面が出ている間は
/// アプリが非アクティブになるので、それだけでは中止しない。背面に移ったら [`cancel`] を呼ぶ。
pub fn start<T: MainThreadOnly + Message + 'static>(
	view: &T,
	token: u64,
	finish: fn(&T, u64, Reply),
) -> Result<(), DeviceError> {
	ready()?;
	FLOW.with_borrow_mut(|flow| flow.accept(token))?;

	let view = Weak::from_retained(&view.retain());

	REPLY.set(Some(Box::new(move |reply| {
		if let Some(view) = view.load() {
			finish(&view, token, reply);
		}
	})));

	// 呼び出し元の処理を抜けてから始め、Engine の処理中に応答しないようにする。
	DispatchQueue::main().exec_async(move || {
		answering(|| {
			let Some(mtm) = MainThreadMarker::new() else {
				return;
			};

			let manager = manager(mtm);
			let permission = status(&manager);
			let step = FLOW.with_borrow_mut(|flow| flow.begin(token, permission));

			run(&manager, step);
		});
	});
	Ok(())
}

/// 番号の合う依頼を取り消す。許可待ちなら、後で許可されても測位を始めない。
pub fn cancel(token: u64) {
	if !FLOW.with_borrow_mut(|flow| flow.cancel(token)) {
		return;
	}

	REPLY.take();
	SERVICE.with(|service| {
		if let Some(service) = service.get() {
			// SAFETY: 作成したメインスレッドで呼ぶ。測位していないときは何も起こらない。
			unsafe { service.manager.stopUpdatingLocation() };
		}
	});
}

/// OS から呼ばれる処理を行う。途中で panic したら、待っている依頼に失敗を返して次を受け付ける。
fn answering(action: impl FnOnce()) {
	let completed = callback(|| {
		action();
		true
	});

	if !completed && FLOW.with_borrow_mut(Flow::abandon) {
		callback(|| reply(Err(DeviceError::Io)));
	}
}

/// 使える状態なら、メインスレッドにいる証拠を返す。
fn ready() -> Result<MainThreadMarker, DeviceError> {
	MainThreadMarker::new()
		.filter(|_| available())
		.ok_or(DeviceError::Unavailable)
}

/// 測位の窓口を返す。初回だけ作り、街区を特定できない精度を指定する。
fn manager(mtm: MainThreadMarker) -> Retained<CLLocationManager> {
	SERVICE.with(|service| {
		let service = service.get_or_init(|| {
			// SAFETY: 状態を持たない NSObject 派生型を new し、返った所有権を Retained に移す。
			let delegate: Retained<Delegate> =
				unsafe { msg_send![super(Delegate::alloc(mtm).set_ivars(())), init] };
			// SAFETY: 実行ループを持つメインスレッドで作り、同じスレッドだけで使う。代理は
			// Service が窓口と同じ期間所有する。精度の定数は変更されない。
			let manager = unsafe {
				let manager = CLLocationManager::new();

				manager.setDesiredAccuracy(kCLLocationAccuracyReduced);
				manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
				manager
			};

			Service {
				manager,
				_delegate: delegate,
			}
		});

		service.manager.clone()
	})
}

/// 状態の管理が決めた次の処理を行う。
fn run(manager: &CLLocationManager, step: Step) {
	match step {
		Step::Wait => {}
		// SAFETY: メインスレッドで呼ぶ。目的の説明があることは start で確認している。
		Step::Ask => unsafe { manager.requestWhenInUseAuthorization() },
		// SAFETY: メインスレッドで呼ぶ。必要な代理のメソッドを二つとも実装している。
		Step::Locate => unsafe { manager.requestLocation() },
		Step::Fail(error) => {
			// SAFETY: メインスレッドで呼ぶ。測位していないときは何も起こらない。
			unsafe { manager.stopUpdatingLocation() };
			reply(Err(error));
		}
	}
}

/// 測位中の依頼だけに答える。中止した後の応答からは、座標も読まない。
fn finish(result: impl FnOnce() -> Reply) {
	if FLOW.with_borrow_mut(Flow::finish) {
		// 依頼は終わっているので、読み取りに失敗しても必ず応答する。
		reply(callback_or(result, || Err(DeviceError::Io)));
	}
}

/// 届け先を取り出してから呼ぶ。呼び出し先が次の依頼を始めてもよい。
fn reply(result: Reply) {
	if let Some(send) = REPLY.take() {
		send(result);
	}
}

/// 今の許可状態を共通の形で返す。
fn status(manager: &CLLocationManager) -> LocationPermission {
	// SAFETY: メインスレッドで、値を返すだけのメソッドを呼ぶ。
	convert(unsafe { manager.authorizationStatus() })
}

/// 将来の不明な状態を許可とみなさない。管理者による制限は拒否として扱う。
fn convert(status: CLAuthorizationStatus) -> LocationPermission {
	use CLAuthorizationStatus as S;

	match status {
		S::NotDetermined => LocationPermission::Prompt,
		S::AuthorizedAlways | S::AuthorizedWhenInUse => LocationPermission::Granted,
		S::Denied | S::Restricted => LocationPermission::Denied,
		_ => LocationPermission::Unknown,
	}
}

/// OS の失敗を固定の種類に直す。
fn reason(error: CLError) -> DeviceError {
	match error {
		CLError::Denied => DeviceError::Denied,
		CLError::LocationUnknown | CLError::Network => DeviceError::Unavailable,
		_ => DeviceError::Io,
	}
}

/// 必要な4つの値だけを読み、丸めた形にする。
fn read(location: &CLLocation) -> Reply {
	// SAFETY: 受け取った不変のオブジェクトから値を読むだけで、参照を残さない。
	let (coordinate, accuracy, time) = unsafe {
		(
			location.coordinate(),
			location.horizontalAccuracy(),
			location.timestamp().timeIntervalSince1970(),
		)
	};

	LocationFix::new(
		coordinate.latitude,
		coordinate.longitude,
		accuracy,
		(time * 1000.0) as i64,
	)
}

#[cfg(test)]
mod tests {
	use super::*;
	use objc2::AllocAnyThread;
	use objc2_core_location::CLLocationCoordinate2D;
	use objc2_foundation::NSDate;

	/// 架空の座標から測定値を作る。測位は行わない。
	fn sample(latitude: f64, longitude: f64, accuracy: f64) -> Retained<CLLocation> {
		// SAFETY: 数値と、作成した日時を渡して初期化する。
		unsafe {
			CLLocation::initWithCoordinate_altitude_horizontalAccuracy_verticalAccuracy_timestamp(
				CLLocation::alloc(),
				CLLocationCoordinate2D {
					latitude,
					longitude,
				},
				99.0,
				accuracy,
				-1.0,
				&NSDate::dateWithTimeIntervalSince1970(1.5),
			)
		}
	}

	/// 座標を丸め、時刻をミリ秒にする。
	#[test]
	fn reads_a_rounded_position() {
		let fix = read(&sample(12.346, -45.676, 20.0)).ok().unwrap();

		assert_eq!(fix.into_parts(), (12.35, -45.68, 20.0, 1500));
	}

	/// 負の精度は、OS が座標を無効としたことを表す。
	#[test]
	fn rejects_an_invalid_position() {
		assert!(read(&sample(12.0, 45.0, -1.0)).is_err());
	}

	/// 未決定、許可、拒否と将来の値を区別する。
	#[test]
	fn authorization() {
		use CLAuthorizationStatus as S;
		assert!(convert(S::NotDetermined) == LocationPermission::Prompt);
		assert!(convert(S::AuthorizedAlways) == LocationPermission::Granted);
		assert!(convert(S::AuthorizedWhenInUse) == LocationPermission::Granted);
		assert!(convert(S::Denied) == LocationPermission::Denied);
		assert!(convert(S::Restricted) == LocationPermission::Denied);
		assert!(convert(CLAuthorizationStatus(99)) == LocationPermission::Unknown);
	}

	/// 拒否、測位元がない場合、それ以外の失敗を区別する。
	#[test]
	fn failure_reasons() {
		assert_eq!(reason(CLError::Denied), DeviceError::Denied);
		assert_eq!(reason(CLError::LocationUnknown), DeviceError::Unavailable);
		assert_eq!(reason(CLError::Network), DeviceError::Unavailable);
		assert_eq!(reason(CLError(99)), DeviceError::Io);
	}

	/// 目的の説明を持たない実行ファイルでは、許可の照会も始めない。
	#[test]
	fn unavailable_without_a_purpose() {
		assert!(!available());
		assert!(permission().is_err());
	}
}
