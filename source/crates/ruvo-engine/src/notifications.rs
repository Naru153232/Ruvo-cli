//! 許可の照会、確認画面、投稿、予約、取り消し、バッジを一件ずつ受け付け、OS からの返答を一度だけ JS に渡す。

use std::sync::Arc;

use ruvo_platform::{
	DeviceError, JsEngine, Notice, NotificationAction, NotificationOutcome, NotificationRequest,
	Platform, ScriptError,
};
use serde_json::Value;

use crate::device::{Gesture, reply};

/// 画面が変わっても古い OS の回答を別の Promise に渡さない。
#[derive(Default)]
pub(super) struct Notifications {
	last_token: u64,
	pending: Option<Pending>,
}

/// JS の依頼と OS 用の番号を対応させる。中止時には所有権を手放す。
struct Pending {
	id: u64,
	token: u64,
	answer: Answer,
	_owner: Arc<()>,
}

/// 許可状態、受付、一覧の応答を取り違えない。
enum Answer {
	Permission,
	Receipt,
	List,
}

/// バッジに指定できる最大の数。
const MAX_BADGE: u64 = 9999;

/// 予約できる最も先の日時。今から 1 年まで。
const MAX_DELAY_MS: u64 = 366 * 24 * 60 * 60 * 1000;

/// 識別子は OS の識別子やファイル名にも使うため、英数字と `.`、`_`、`-` の 64 文字まで。
pub(crate) fn valid_id(id: &str) -> bool {
	!id.is_empty()
		&& id.len() <= 64
		&& id
			.bytes()
			.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// タイトルは一行、本文は改行を許す。長さと制御文字を確認する。
fn text(title: &str, body: &str) -> Result<(), DeviceError> {
	if title.len() > 256 || body.len() > 1024 {
		return Err(DeviceError::TooLarge);
	}

	if title
		.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
		.is_empty()
		|| title
			.chars()
			.any(|c| c.is_ascii_control() || matches!(c, '\u{2028}' | '\u{2029}'))
		|| body.chars().any(|c| c != '\n' && c.is_ascii_control())
	{
		return Err(DeviceError::Invalid);
	}

	Ok(())
}

/// 0 から上限までの整数だけを受け付ける。
fn badge(value: &Value) -> Result<u32, DeviceError> {
	match value.as_u64() {
		Some(count) if count <= MAX_BADGE => Ok(count as u32),
		_ => Err(DeviceError::Invalid),
	}
}

/// 投稿の内容を検査する。省略できる項目に `null` も認める。
fn notice(value: &Value, now_ms: u64) -> Result<Notice, DeviceError> {
	let Value::Object(fields) = value else {
		return Err(DeviceError::Invalid);
	};
	let known = ["id", "title", "body", "link", "badge", "at"];

	if fields.keys().any(|key| !known.contains(&key.as_str())) {
		return Err(DeviceError::Invalid);
	}

	let optional = |key: &str| fields.get(key).filter(|value| !value.is_null());
	let string = |key: &str| -> Result<Option<String>, DeviceError> {
		match optional(key) {
			None => Ok(None),
			Some(Value::String(text)) => Ok(Some(text.clone())),
			Some(_) => Err(DeviceError::Invalid),
		}
	};
	let title = string("title")?.ok_or(DeviceError::Invalid)?;
	let body = string("body")?.unwrap_or_default();
	let id = string("id")?;
	let link = string("link")?;

	text(&title, &body)?;

	if id.as_deref().is_some_and(|id| !valid_id(id)) {
		return Err(DeviceError::Invalid);
	}

	if let Some(url) = &link {
		if url.len() > crate::engine::LINK_BYTES {
			return Err(DeviceError::TooLarge);
		}

		if url.is_empty() || url.chars().any(char::is_control) {
			return Err(DeviceError::Invalid);
		}
	}

	let badge = optional("badge").map(badge).transpose()?;
	let at = match optional("at") {
		None => None,
		Some(value) => {
			let at = value.as_u64().ok_or(DeviceError::Invalid)?;

			if at > now_ms.saturating_add(MAX_DELAY_MS) {
				return Err(DeviceError::Invalid);
			}

			// 過去の日時は、すぐに出す通知として扱う。
			(at > now_ms).then_some(at)
		}
	};

	Ok(Notice {
		id,
		title,
		body,
		link,
		badge,
		at,
	})
}

/// JS の型定義を経由しない呼び出しでも、文字列の長さと制御文字を確認する。
fn parse(args: &[Value], now_ms: u64) -> Result<NotificationAction, DeviceError> {
	use NotificationAction::*;

	match args {
		[Value::String(method)] if method == "query" => Ok(Query),
		[Value::String(method)] if method == "request" => Ok(Request),
		[Value::String(method)] if method == "requestSound" => Ok(RequestSound),
		[Value::String(method)] if method == "scheduled" => Ok(ListScheduled),
		[Value::String(method), Value::String(id)] if method == "unschedule" && valid_id(id) => {
			Ok(Unschedule(id.clone()))
		}
		[Value::String(method), value, Value::Bool(sound)] if method == "schedule" => {
			let item = notice(value, now_ms)?;

			if item.id.is_none() || item.at.is_none() {
				return Err(DeviceError::Invalid);
			}

			Ok(Schedule(item, *sound))
		}
		[
			Value::String(method),
			Value::String(title),
			Value::String(body),
		] if method == "show" => {
			text(title, body)?;
			Ok(Show {
				title: title.clone(),
				body: body.clone(),
			})
		}
		[Value::String(method), value] if method == "post" => Ok(Post(notice(value, now_ms)?)),
		[Value::String(method), Value::String(id)] if method == "remove" => {
			if !valid_id(id) {
				return Err(DeviceError::Invalid);
			}

			Ok(Cancel(Some(id.clone())))
		}
		[Value::String(method)] if method == "removeAll" => Ok(Cancel(None)),
		[Value::String(method), count] if method == "badge" => Ok(Badge(badge(count)?)),
		_ => Err(DeviceError::Invalid),
	}
}

/// OS の時計で今の UNIX 時刻をミリ秒で返す。予約の日時はアプリと同じ壁時計で比べる。
fn wall_clock_ms() -> u64 {
	std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map_or(0, |elapsed| elapsed.as_millis() as u64)
}

impl Notifications {
	/// JS が止まったので、答えを受け取る先のない依頼を取り消す。
	pub(super) fn stop(&mut self, platform: &mut impl Platform) {
		if let Some(old) = self.pending.take() {
			platform.cancel_notification(old.token);
		}
	}

	/// 即時拒否を返す。OS が要求を受け付けた場合だけ非同期の完了を待つ。
	pub(super) fn request(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
		gesture: &mut Gesture,
		id: u64,
		args: &[Value],
	) -> Result<(), ScriptError> {
		if id == 0 || id > (1 << 53) - 1 {
			return Ok(());
		}

		let same = self.pending.as_ref().is_some_and(|p| p.id == id);

		if let [Value::String(method)] = args
			&& method == "cancel"
		{
			if same && let Some(old) = self.pending.take() {
				platform.cancel_notification(old.token);
			}

			return Ok(());
		}

		if !same && let Err(error) = self.start(platform, gesture, id, args) {
			reply(js, platform.now(), id, Err(error))?;
		}

		Ok(())
	}

	/// 権限の要求と従来の投稿は押下ごとに一度だけ。未来の予約は OS 側でも許可を確認する。
	fn start(
		&mut self,
		platform: &mut impl Platform,
		gesture: &mut Gesture,
		id: u64,
		args: &[Value],
	) -> Result<(), DeviceError> {
		if !platform.supports_notifications() {
			return Err(DeviceError::Unavailable);
		}

		use NotificationAction::*;
		let action = parse(args, wall_clock_ms())?;
		let quiet = matches!(
			action,
			Query | Cancel(_) | Badge(_) | ListScheduled | Schedule(..) | Unschedule(_)
		);

		if !quiet && !gesture.take_prompt() {
			return Err(DeviceError::Denied);
		}

		if self.pending.is_some() || self.last_token >= i64::MAX as u64 {
			return Err(DeviceError::Busy);
		}

		self.last_token += 1;
		let token = self.last_token;
		let answer = match action {
			Query | Request | RequestSound => Answer::Permission,
			ListScheduled => Answer::List,
			_ => Answer::Receipt,
		};
		let owner = Arc::new(());

		platform.start_notification(NotificationRequest {
			token,
			action,
			owner: Arc::downgrade(&owner),
		})?;
		self.pending = Some(Pending {
			id,
			token,
			answer,
			_owner: owner,
		});
		Ok(())
	}

	/// 投稿の返事と許可の返事を混同せず、期限切れや二重の通知を無視する。
	pub(super) fn complete(
		&mut self,
		js: &mut impl JsEngine,
		now: ruvo_platform::Time,
		token: u64,
		result: Result<NotificationOutcome, DeviceError>,
	) -> Result<bool, ScriptError> {
		use NotificationOutcome::*;
		let Some(job) = self.pending.take_if(|job| job.token == token) else {
			return Ok(false);
		};
		let result = result.and_then(|answer| match (job.answer, answer) {
			(Answer::Receipt, Posted) => Ok(None),
			(Answer::List, Scheduled(items))
				if items.len() <= 64
					&& items
						.iter()
						.all(|(id, at, _)| valid_id(id) && *at < (1 << 53)) =>
			{
				serde_json::to_string(&items)
					.map(Some)
					.map_err(|_| DeviceError::Io)
			}
			(Answer::Permission, Granted) => Ok(Some("granted".to_owned())),
			(Answer::Permission, Prompt) => Ok(Some("prompt".to_owned())),
			(Answer::Permission, Denied) => Ok(Some("denied".to_owned())),
			(Answer::Receipt | Answer::List, Denied) => Err(DeviceError::Denied),
			_ => Err(DeviceError::Io),
		});

		reply(js, now, job.id, result)?;
		Ok(true)
	}
}
