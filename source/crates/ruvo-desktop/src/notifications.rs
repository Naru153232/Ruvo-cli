//! 端末の通知をすぐに出す。Linux は通知サービス (D-Bus)、Windows はトーストを使う。
//!
//! 主な機能
//! - 許可の照会。どちらの OS もアプリからの確認画面はないので、許可とする
//! - 通知の表示
//!
//! 日時の予約、取り消し、バッジ、押したときのリンクは未対応。

use ruvo_platform::{DeviceError, NotificationAction, NotificationOutcome, NotificationRequest};

use crate::native::{Outcome, deliver};

/// 操作を始める。
pub(crate) fn start(request: NotificationRequest) -> Result<(), DeviceError> {
	let NotificationRequest { token, action, .. } = request;
	let (title, body) = match action {
		NotificationAction::Query | NotificationAction::Request => {
			deliver(Outcome::Notification(
				token,
				Ok(NotificationOutcome::Granted),
			));
			return Ok(());
		}
		NotificationAction::Show { title, body } => (title, body),
		// 表示できない指定は、無視せずに断る。
		NotificationAction::Post(notice)
			if notice.at.is_none() && notice.badge.is_none() && notice.link.is_none() =>
		{
			(notice.title, notice.body)
		}
		_ => return Err(DeviceError::Unavailable),
	};

	std::thread::Builder::new()
		.name("ruvo-notification".to_owned())
		.spawn(move || deliver(Outcome::Notification(token, show(&title, &body))))
		.map(|_| ())
		.map_err(|_| DeviceError::Io)
}

/// 通知を1件出す。
fn show(title: &str, body: &str) -> Result<NotificationOutcome, DeviceError> {
	// Linux の通知サービスは本文をマークアップとして読むことがあるので、記号を置き換える。
	#[cfg(target_os = "linux")]
	let body = &body
		.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;");

	notify_rust::Notification::new()
		.summary(title)
		.body(body)
		.show()
		.map(|_| NotificationOutcome::Posted)
		.map_err(|_| DeviceError::Io)
}
