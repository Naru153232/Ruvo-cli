//! iOS と macOS のローカル通知。許可の確認を含む UI 操作はメインキューに集める。
//!
//! - 許可の照会と確認画面
//! - 即時の投稿、日時を指定した予約、取り消し、バッジ
//! - 押された通知の受け取り ([`listen`]、[`set_wake`]、[`take_pressed`])

#![cfg(target_vendor = "apple")]

use std::cell::{OnceCell, RefCell};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod platform;
mod settings;

use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_foundation::{
	NSArray, NSBundle, NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSString,
};
use objc2_user_notifications::{
	UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
	UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions as Presentation,
	UNNotificationRequest, UNNotificationResponse, UNNotificationSound,
	UNTimeIntervalNotificationTrigger, UNUserNotificationCenter as Center,
	UNUserNotificationCenterDelegate,
};
use ruvo_host_apple::{callback, callback_or, guarded_class};
use ruvo_platform::{
	DeviceError, Notice, NotificationAction, NotificationOutcome, NotificationRequest,
};

/// 識別子を省いた即時通知が使う、共通の識別子。
const SHARED_ID: &str = "ruvo.local";

/// アプリが付けた識別子の前に付ける。ほかの仕組みが出した通知と混ぜない。
const ID_PREFIX: &str = "ruvo.app.";

/// 通知に持たせるリンクのキー。
const LINK_KEY: &str = "ruvo.link";
/// 予約日時を秒に丸めずに一覧へ戻すためのキー。
const AT_KEY: &str = "ruvo.at";

/// 押された通知。アプリの識別子と、押したときに開くリンク。
pub type Pressed = (Option<String>, Option<String>);

/// OS からのエラー本文や利用者の情報は JS に渡さない。
type Reply = Result<NotificationOutcome, DeviceError>;

guarded_class!(
	/// 表示中のアプリでもユーザーの設定に沿ったバナーと履歴への掲載を求める。
	// SAFETY: NSObject の初期化と解放をそのまま使う。保持する状態がなく、OS の任意の
	// コールバックスレッドで呼ばれても UI オブジェクトに触れない。
	#[unsafe(super(NSObject))]
	#[name = "RuvoLocalNotificationDelegate"]
	struct Delegate;

	// SAFETY: 継承した NSObject が各メソッドの所有権とスレッド条件を満たす。
	unsafe impl NSObjectProtocol for Delegate {}

	// SAFETY: OS が保有する引数はメソッドの実行中だけ借り、どのスレッドでも同期的に返す。
	unsafe impl UNUserNotificationCenterDelegate for Delegate {
		/// 受け取った完了ブロックを同じスレッドで一度だけ呼ぶ。
		// SAFETY: Apple の引数型と順序に合わせ、借りた通知やブロックを保持しない。
		#[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
		fn present(
			&self,
			_center: &Center,
			notice: &UNNotification,
			finish: &DynBlock<dyn Fn(Presentation)>,
		) {
			let mut options = Presentation::List | Presentation::Banner | Presentation::Badge;

			if notice.request().content().sound().is_some() {
				options |= Presentation::Sound;
			}

			finish.call((options,));
		}

		/// 通知が押された。停止中のアプリを通知から開いたときも、起動の後に届く。
		// SAFETY: Apple の引数型と順序に合わせ、借りた応答から文字列だけを写して保持しない。
		#[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
		fn receive(
			&self,
			_center: &Center,
			response: &UNNotificationResponse,
			finish: &DynBlock<dyn Fn()>,
		) {
			// 読み取りに失敗しても、下の完了ブロックは呼んで OS を待たせない。
			callback(|| {
				// 閉じる操作などは、アプリを開く操作ではない。
				// SAFETY: OS が定義する定数で、アプリの実行中は有効。
				let open = response
					.actionIdentifier()
					.isEqualToString(unsafe { UNNotificationDefaultActionIdentifier });

				if open {
					let pressed = read_pressed(&response.notification().request());

					DispatchQueue::main().exec_async(move || {
						callback(move || deliver(pressed));
					});
				}
			});

			finish.call(());
		}
	}
);

/// 押された通知をメインスレッドで預かり、ホストに知らせる。
fn deliver(pressed: Pressed) {
	if MainThreadMarker::new().is_none() {
		return;
	}

	PRESSED.with(|queue| queue.borrow_mut().push(pressed));
	WAKE.with(|wake| {
		if let Some(wake) = wake.borrow().as_ref() {
			wake();
		}
	});
}

/// 通知の識別子と、付けておいたリンクを取り出す。共通の枠の即時通知は識別子なし。
fn read_pressed(request: &UNNotificationRequest) -> Pressed {
	let identifier = request.identifier().to_string();
	let id = identifier.strip_prefix(ID_PREFIX).map(str::to_owned);
	let info = request.content().userInfo();
	let key = NSString::from_str(LINK_KEY);
	let link = info
		.objectForKey(&*key)
		.and_then(|value| value.downcast::<NSString>().ok())
		.map(|value| value.to_string());

	(id, link)
}

thread_local! {
	/// センターの delegate は弱参照なので、アプリのメインスレッドで一つだけ保持する。
	static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };

	/// 押されたが、まだ Engine に渡していない通知。
	static PRESSED: RefCell<Vec<Pressed>> = const { RefCell::new(Vec::new()) };

	/// 通知が押されたことをホストに知らせる。
	static WAKE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// バンドルのない CLI からは通知センターを開けない。照会では許可画面を出さない。
pub fn available() -> bool {
	MainThreadMarker::new().is_some() && NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// 初めて通知が必要になった時点で、メインスレッドでのみセンターに登録する。
fn center(_mtm: MainThreadMarker) -> Retained<Center> {
	let center = Center::currentNotificationCenter();

	DELEGATE.with(|cell| {
		cell.get_or_init(|| {
			// SAFETY: 状態を持たない NSObject 派生型をメインスレッドで new し、返った
			// +1 所有権を Retained に移す。メインスレッド終了まで DELEGATE が所有する。
			let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::class(), new] };

			center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
			delegate
		});
	});
	center
}

/// 押された通知を受け取れるようにする。停止中のアプリを通知から開いたときにも届くよう、
/// ホストは起動が終わるまでに呼ぶ。
pub fn listen(mtm: MainThreadMarker) {
	if available() {
		center(mtm);
	}
}

/// 通知が押されるたびに呼ぶ処理を登録する。先に届いた分があれば、すぐに一度呼ぶ。
pub fn set_wake(_mtm: MainThreadMarker, wake: Box<dyn Fn()>) {
	let waiting = PRESSED.with(|queue| !queue.borrow().is_empty());

	if waiting {
		wake();
	}

	WAKE.with(|slot| *slot.borrow_mut() = Some(wake));
}

/// 押された通知を、届いた順に取り出す。
pub fn take_pressed(_mtm: MainThreadMarker) -> Vec<Pressed> {
	PRESSED.with(|queue| queue.take())
}

/// OS の判定を共通の状態にまとめる。将来の不明な値を許可とみなさない。
fn state(status: UNAuthorizationStatus) -> Reply {
	use NotificationOutcome::*;
	use UNAuthorizationStatus as S;

	match status {
		S::NotDetermined => Ok(Prompt),
		S::Authorized | S::Provisional | S::Ephemeral => Ok(Granted),
		S::Denied => Ok(Denied),
		_ => Err(DeviceError::Unavailable),
	}
}

/// OS のコールバックは任意のスレッドに届くため、メインキューへ戻して寿命を確認する。
struct Job {
	request: NotificationRequest,
	active: Box<dyn Fn(MainThreadMarker) -> bool + Send + Sync>,
	reply: Box<dyn Fn(MainThreadMarker, Reply) + Send + Sync>,
}

impl Job {
	/// 中止と画面の破棄を操作の直前にも反映する。
	fn on_main(self: &Arc<Self>, apply: impl FnOnce(&Arc<Job>, MainThreadMarker) + Send + 'static) {
		let job = self.clone();

		DispatchQueue::main().exec_async(move || {
			callback(move || {
				if let Some(mtm) = MainThreadMarker::new()
					&& job.request.owner.upgrade().is_some()
				{
					job.run_or_fail(mtm, apply);
				}
			});
		});
	}

	/// 処理が途中で panic しても、呼び出し元には失敗を返して待たせない。
	/// 応答の後で失敗した場合の二度目の応答は、届け先の側で捨てる。
	fn run_or_fail(
		self: &Arc<Self>,
		mtm: MainThreadMarker,
		apply: impl FnOnce(&Arc<Job>, MainThreadMarker),
	) {
		let completed = callback(|| {
			apply(self, mtm);
			true
		});

		if !completed {
			callback(|| (self.reply)(mtm, Err(DeviceError::Io)));
		}
	}

	/// OS の応答ブロックの本体。結果を読めなくても、失敗として呼び出し元に返す。
	fn answer(self: &Arc<Self>, read: impl FnOnce() -> Reply) {
		let result = callback_or(read, || Err(DeviceError::Io));

		callback(|| self.on_main(move |job, mtm| (job.reply)(mtm, result)));
	}

	/// 明示的な操作に応じて表示とバッジ、指定がある場合だけ通知音の権限を申請する。
	fn ask(self: &Arc<Self>, mtm: MainThreadMarker) {
		let job = self.clone();
		let block = RcBlock::new(move |answer: Bool, error: *mut NSError| {
			job.answer(|| {
				if !error.is_null() {
					Err(DeviceError::Io)
				} else if answer.as_bool() {
					Ok(NotificationOutcome::Granted)
				} else {
					Ok(NotificationOutcome::Denied)
				}
			});
		});

		let mut options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge;

		if matches!(self.request.action, NotificationAction::RequestSound) {
			options |= UNAuthorizationOptions::Sound;
		}

		center(mtm).requestAuthorizationWithOptions_completionHandler(options, &block);
	}

	/// 許可済みのときだけ同じ識別子で即時投稿する。音、リンク、ユーザー情報は付けない。
	fn post(self: &Arc<Self>, mtm: MainThreadMarker, title: &str, body: &str) {
		let content = UNMutableNotificationContent::new();

		content.setTitle(&NSString::from_str(title));
		content.setBody(&NSString::from_str(body));
		let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
			&NSString::from_str(SHARED_ID),
			&content,
			None,
		);

		self.add(mtm, &request);
	}

	/// 識別子、リンク、バッジ、日時を付けて投稿か予約をする。通知音は明示されたときだけ付ける。
	fn post_notice(self: &Arc<Self>, mtm: MainThreadMarker, notice: &Notice) {
		let content = UNMutableNotificationContent::new();

		content.setTitle(&NSString::from_str(&notice.title));
		content.setBody(&NSString::from_str(&notice.body));

		if let Some(count) = notice.badge {
			content.setBadge(Some(&NSNumber::new_u32(count)));
		}

		if matches!(self.request.action, NotificationAction::Schedule(_, true)) {
			content.setSound(Some(&UNNotificationSound::defaultSound()));
		}

		if notice.link.is_some() || notice.at.is_some() {
			let link = notice.link.as_deref().map(NSString::from_str);
			let at = notice.at.map(|at| NSString::from_str(&at.to_string()));
			let link_key = NSString::from_str(LINK_KEY);
			let at_key = NSString::from_str(AT_KEY);
			let mut keys = Vec::new();
			let mut values = Vec::new();

			for (key, value) in [(&link_key, link), (&at_key, at)] {
				if let Some(value) = value {
					keys.push(&**key);
					values.push(value);
				}
			}

			let info = NSDictionary::<NSString, NSString>::from_retained_objects(&keys, &values);

			// SAFETY: 型引数だけを外す。キーと値はどちらも NSString で、通知に保存できる型だけを入れる。
			unsafe { content.setUserInfo(info.cast_unchecked::<AnyObject, AnyObject>()) };
		}

		// 時刻の差は OS が数え直す。予約の時点で過去なら、Engine が即時に変えている。
		let trigger = notice.at.map(|at| {
			let delay = at.saturating_sub(now_ms()) as f64 / 1000.0;

			UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(
				delay.max(1.0),
				false,
			)
		});
		let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
			&NSString::from_str(&identifier(notice.id.as_deref())),
			&content,
			trigger.as_deref().map(|trigger| &**trigger),
		);

		self.add(mtm, &request);
	}

	/// このアプリが識別子を付けた予約だけを取り出す。本文やリンクは読み出さない。
	fn scheduled(self: &Arc<Self>, mtm: MainThreadMarker) {
		let job = self.clone();
		let block = RcBlock::new(move |list: NonNull<NSArray<UNNotificationRequest>>| {
			job.answer(|| {
				// SAFETY: OS が応答中に保持する配列をその場で読み、Rust の値だけを持ち帰る。
				let list = unsafe { list.as_ref() };
				let mut items = Vec::new();
				let key = NSString::from_str(AT_KEY);

				for index in 0..list.count() {
					let request = list.objectAtIndex(index);
					let name = request.identifier().to_string();
					let Some(id) = name.strip_prefix(ID_PREFIX) else {
						continue;
					};
					let content = request.content();
					let at = content
						.userInfo()
						.objectForKey(&*key)
						.and_then(|v| v.downcast::<NSString>().ok())
						.and_then(|s| s.to_string().parse::<u64>().ok())
						.or_else(|| {
							let trigger = request
								.trigger()?
								.downcast::<UNTimeIntervalNotificationTrigger>()
								.ok()?;

							Some(
								(trigger.nextTriggerDate()?.timeIntervalSince1970() * 1000.0)
									as u64,
							)
						});

					if let Some(at) = at {
						items.push((id.to_owned(), at, content.sound().is_some()));
					}
				}

				Ok(NotificationOutcome::Scheduled(items))
			});
		});

		center(mtm).getPendingNotificationRequestsWithCompletionHandler(&block);
	}

	/// 予約中と表示済みの両方から消す。OS は完了を返さないので、すぐに受け付けたと返す。
	fn remove(self: &Arc<Self>, mtm: MainThreadMarker, id: Option<&str>) {
		let center = center(mtm);

		match id {
			Some(id) => {
				let ids =
					NSArray::from_retained_slice(&[NSString::from_str(&identifier(Some(id)))]);

				center.removePendingNotificationRequestsWithIdentifiers(&ids);
				center.removeDeliveredNotificationsWithIdentifiers(&ids);
			}
			None => {
				center.removeAllPendingNotificationRequests();
				center.removeAllDeliveredNotifications();
			}
		}

		(self.reply)(mtm, Ok(NotificationOutcome::Posted));
	}

	/// アイコンのバッジを変える。iOS 16、macOS 13 より前の OS では対応していないと返す。
	fn badge(self: &Arc<Self>, mtm: MainThreadMarker, count: u32) {
		let center = center(mtm);

		if !center.respondsToSelector(sel!(setBadgeCount:withCompletionHandler:)) {
			return (self.reply)(mtm, Err(DeviceError::Unavailable));
		}

		let job = self.clone();
		let block = RcBlock::new(move |error: *mut NSError| {
			job.answer(|| {
				if error.is_null() {
					Ok(NotificationOutcome::Posted)
				} else {
					Err(DeviceError::Io)
				}
			});
		});

		center.setBadgeCount_withCompletionHandler(count as isize, Some(&block));
	}

	/// 通知センターに渡し、受け付けたかどうかを返す。
	fn add(self: &Arc<Self>, mtm: MainThreadMarker, request: &UNNotificationRequest) {
		let job = self.clone();
		let block = RcBlock::new(move |error: *mut NSError| {
			job.answer(|| {
				if error.is_null() {
					Ok(NotificationOutcome::Posted)
				} else {
					Err(DeviceError::Io)
				}
			});
		});

		center(mtm).addNotificationRequest_withCompletionHandler(request, Some(&block));
	}

	/// OS の現在の設定を使い、拒否後の再申請や暗黙の許可要求を防ぐ。
	fn apply(self: &Arc<Self>, mtm: MainThreadMarker, status: Reply) {
		use NotificationAction::*;
		use NotificationOutcome::*;

		// OS からの照会に時間が掛かった間に、画面が非アクティブになっている場合がある。
		if !matches!(
			self.request.action,
			Query | Cancel(_) | Badge(_) | Unschedule(_) | ListScheduled
		) && !(self.active)(mtm)
		{
			return (self.reply)(mtm, Err(DeviceError::Denied));
		}

		match (&self.request.action, status) {
			(Request, Ok(Prompt)) | (RequestSound, Ok(Prompt | Granted)) => self.ask(mtm),
			(ListScheduled, Ok(_)) => self.scheduled(mtm),
			(Unschedule(id), Ok(_)) => {
				let ids =
					NSArray::from_retained_slice(&[NSString::from_str(&identifier(Some(id)))]);

				center(mtm).removePendingNotificationRequestsWithIdentifiers(&ids);
				(self.reply)(mtm, Ok(Posted));
			}
			(Schedule(notice, _), Ok(Granted)) if notice.at.is_some_and(|at| at > now_ms()) => {
				self.post_notice(mtm, notice);
			}
			(Schedule(..), Ok(Granted)) => (self.reply)(mtm, Err(DeviceError::Invalid)),
			(Show { title, body }, Ok(Granted)) => self.post(mtm, title, body),
			(Post(notice), Ok(Granted)) => self.post_notice(mtm, notice),
			(Badge(count), Ok(Granted)) => self.badge(mtm, *count),
			(Cancel(id), Ok(_)) => self.remove(mtm, id.as_deref()),
			(Show { .. } | Post(_) | Badge(_) | Schedule(..), Ok(_)) => {
				(self.reply)(mtm, Err(DeviceError::Denied))
			}
			(_, other) => (self.reply)(mtm, other),
		}
	}
}

/// アプリの識別子を、通知センターの識別子に変える。
fn identifier(id: Option<&str>) -> String {
	id.map_or_else(|| SHARED_ID.to_owned(), |id| format!("{ID_PREFIX}{id}"))
}

/// 今の UNIX 時刻をミリ秒で返す。
fn now_ms() -> u64 {
	std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// 画面は弱参照で借りる。OS の返事を待つ間に閉じた画面や Engine を生かし続けない。
pub fn start<T: MainThreadOnly + Message + 'static>(
	view: &T,
	request: NotificationRequest,
	active: fn(&T) -> bool,
	finish: fn(&T, u64, Reply),
) {
	if request.owner.upgrade().is_none() {
		return;
	}

	let mtm = view.mtm();
	let weak = Arc::new(MainThreadBound::new(
		Weak::from_retained(&view.retain()),
		mtm,
	));
	let screen = weak.clone();
	let token = request.token;
	let answered = AtomicBool::new(false);
	let job = Arc::new(Job {
		request,
		active: Box::new(move |mtm| screen.get(mtm).load().is_some_and(|view| active(&view))),
		reply: Box::new(move |mtm, result| {
			// 失敗からの応答が重なっても、画面には一度だけ返す。
			if answered.swap(true, Ordering::Relaxed) {
				return;
			}

			if let Some(view) = weak.get(mtm).load() {
				finish(&view, token, result);
			}
		}),
	});

	if !available() {
		return job.on_main(|job, mtm| (job.reply)(mtm, Err(DeviceError::Unavailable)));
	}

	// 初回描画の途中で OS の確認を開始せず、アプリの起動処理から抜けてから照会する。
	job.on_main(|job, mtm| settings::lookup(job.clone(), mtm));
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 将来の状態を含めて、未決定、拒否、暫定許可を区別する。
	#[test]
	fn authorization() {
		use NotificationOutcome::*;
		use UNAuthorizationStatus as S;
		assert_eq!(state(S::NotDetermined), Ok(Prompt));
		assert_eq!(state(S::Denied), Ok(Denied));

		for status in [S::Authorized, S::Provisional, S::Ephemeral] {
			assert_eq!(state(status), Ok(Granted));
		}

		assert_eq!(
			state(UNAuthorizationStatus(999)),
			Err(DeviceError::Unavailable)
		);
	}
}
