//! 初回起動などで OS の返事が来ない場合も、設定照会がそれ以降の操作を塞がないようにする。

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::MainThreadMarker;
use objc2_user_notifications::UNNotificationSettings;
use ruvo_host_apple::{callback, callback_or};

use super::{Job, Reply, center, state};
use ruvo_platform::DeviceError;

/// 非同期の応答が重なっても最初の一件だけが元の依頼を受け取る。
struct Lookup(Mutex<Option<Arc<Job>>>);

impl Lookup {
	/// 元の依頼を一度だけ取り出す。中止後や二度目の回答では処理を始めない。
	fn take(&self) -> Option<Arc<Job>> {
		let job = self.0.lock().ok()?.take()?;

		job.request.owner.upgrade()?;
		Some(job)
	}

	/// 結果と期限切れは同じ入口を使い、ロックを外してからアプリに応答する。
	fn finish(&self, mtm: MainThreadMarker, result: Reply) {
		if let Some(job) = self.take() {
			job.run_or_fail(mtm, |job, mtm| job.apply(mtm, result));
		}
	}

	/// 照会だけを再試行できるようにし、許可画面と投稿の二重実行を防ぐ。
	fn query(self: &Arc<Self>, mtm: MainThreadMarker) {
		let active = self.0.lock().is_ok_and(|slot| {
			slot.as_ref()
				.is_some_and(|job| job.request.owner.upgrade().is_some())
		});

		if !active {
			return;
		}

		let pending = Arc::downgrade(self);
		let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
			// 設定を読めなくても、失敗を返して依頼を終える。
			let status = callback_or(
				// SAFETY: OS は設定をこのコールバック中保持する。呼び出されたスレッドで同期的に
				// 列挙値だけを読み、参照やポインタをメインキューには持ち出さない。
				|| state(unsafe { settings.as_ref() }.authorizationStatus()),
				|| Err(DeviceError::Io),
			);

			callback(|| {
				let pending = pending.clone();

				DispatchQueue::main().exec_async(move || {
					callback(|| {
						if let Some(mtm) = MainThreadMarker::new()
							&& let Some(lookup) = pending.upgrade()
						{
							lookup.finish(mtm, status);
						}
					});
				});
			});
		});

		center(mtm).getNotificationSettingsWithCompletionHandler(&block);
	}
}

/// 設定照会中だけ一度の再試行と期限を設ける。許可画面での利用者の判断には期限を設けない。
pub(super) fn lookup(job: Arc<Job>, mtm: MainThreadMarker) {
	let pending = Arc::new(Lookup(Mutex::new(Some(job))));
	let expiry = pending.clone();
	let deadline = DispatchTime::try_from(Duration::from_secs(8)).unwrap_or(DispatchTime::NOW);

	if DispatchQueue::main()
		.after(deadline, move || {
			callback(|| {
				if let Some(mtm) = MainThreadMarker::new() {
					expiry.finish(mtm, Err(DeviceError::Io));
				}
			});
		})
		.is_err()
	{
		return pending.finish(mtm, Err(DeviceError::Io));
	}

	pending.query(mtm);
	let retry = DispatchTime::try_from(Duration::from_secs(2)).unwrap_or(DispatchTime::NOW);
	let _ = DispatchQueue::main().after(retry, move || {
		// 再試行の失敗は、期限の処理が代わりに応答する。
		callback(|| {
			if let Some(mtm) = MainThreadMarker::new() {
				pending.query(mtm);
			}
		});
	});
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::{NotificationAction, NotificationRequest};

	/// OS に触れず、許可の確認を一件保留する。
	fn pending(owner: &Arc<()>) -> Lookup {
		Lookup(Mutex::new(Some(Arc::new(Job {
			request: NotificationRequest {
				token: 1,
				action: NotificationAction::Request,
				owner: Arc::downgrade(owner),
			},
			active: Box::new(|_| true),
			reply: Box::new(|_, _| unreachable!("通知センターを呼ばないテスト")),
		}))))
	}

	/// 初回、再試行、期限の三つの応答が届いても、申請を始められるのは一度だけ。
	#[test]
	fn only_first_response_can_start_an_action() {
		let owner = Arc::new(());
		let lookup = pending(&owner);

		assert!(lookup.take().is_some());
		assert!(lookup.take().is_none());
		assert!(lookup.take().is_none());
	}

	/// 照会中に中止した場合、再試行に応答しても許可画面は出せない。
	#[test]
	fn cancellation_discards_the_lookup() {
		let owner = Arc::new(());
		let lookup = pending(&owner);

		drop(owner);
		assert!(lookup.take().is_none());
		assert!(lookup.0.lock().unwrap().is_none());
	}
}
