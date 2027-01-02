//! OS のサービスへの依頼を検査し、後から届く結果を一つの Promise にだけ返す。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::{Engine, prelude::BASE64_STANDARD};
use ruvo_platform::{
	DeviceError, FILE_BYTES, HTTP_RAW_BYTES, HttpRequest, HttpResponse, JsEngine,
	NATIVE_REPLY_BYTES, NativeCall, PickKind, Platform, SERVICE_IN_FLIGHT, ScriptError, SecretOp,
	ServiceReply, ServiceRequest, ShareContent, SocketOp, Time,
};
use serde_json::{Map, Value, json};

use crate::device::{Gesture, reply};

/// JS の Promise の番号。内容や秘密の値は、ホストに渡した後は保持しない。
struct Pending {
	id: u64,
	prompt: bool,
	/// 応答の本文を base64 で返す通信。
	raw: bool,
}

/// 画面を作り直した回数。ホストの番号の上位に入れ、前の画面への遅い結果と区別する。
static ENGINES: AtomicU64 = AtomicU64::new(0);

/// ホスト用の番号ごとに待機中の依頼を管理する。
pub(super) struct Services {
	last_token: u64,
	pending: BTreeMap<u64, Pending>,
	/// 設定の `allowHttp`。
	pub(super) allow_http: bool,
	/// 設定がなくて `http://` か `ws://` を断ったか。Engine が読み取って理由を記録する。
	pub(super) refused_http: bool,
}

impl Default for Services {
	/// 番号の上位 32 ビットは Engine ごとに変える。
	fn default() -> Self {
		Self {
			last_token: ENGINES.fetch_add(1, Ordering::Relaxed) << 32,
			pending: BTreeMap::new(),
			allow_http: false,
			refused_http: false,
		}
	}
}

/// アプリが付ける接続の番号を読む。
fn socket(text: &str) -> Result<u32, DeviceError> {
	text.parse().map_err(|_| DeviceError::Invalid)
}

/// 通信の内容を取り出す。知らない項目や文字列以外の値を拒否する。
fn http(source: &str) -> Result<HttpRequest, DeviceError> {
	let value: Value = serde_json::from_str(source).map_err(|_| DeviceError::Invalid)?;
	let text = |name: &str| value.get(name).and_then(Value::as_str);
	let headers = value
		.get("headers")
		.and_then(Value::as_object)
		.ok_or(DeviceError::Invalid)?
		.iter()
		.map(|(name, value)| {
			let value = value.as_str().ok_or(DeviceError::Invalid)?;

			Ok((name.clone(), value.to_owned()))
		})
		.collect::<Result<Vec<_>, DeviceError>>()?;
	let raw = value.get("raw") == Some(&Value::Bool(true));
	let body = match value.get("body") {
		None | Some(Value::Null) => None,
		Some(Value::String(body)) if raw => {
			// 復号する前に大きさを確かめ、上限を超えるメモリを確保しない。
			if body.len() > HTTP_RAW_BYTES.div_ceil(3) * 4 {
				return Err(DeviceError::TooLarge);
			}

			Some(
				BASE64_STANDARD
					.decode(body)
					.map_err(|_| DeviceError::Invalid)?,
			)
		}
		Some(Value::String(body)) => Some(body.clone().into_bytes()),
		Some(_) => return Err(DeviceError::Invalid),
	};

	Ok(HttpRequest {
		method: text("method").ok_or(DeviceError::Invalid)?.to_owned(),
		url: text("url").ok_or(DeviceError::Invalid)?.to_owned(),
		headers,
		body,
		raw,
		binary: false,
	})
}

/// 引数の数と型を確かめ、ホストが所有できる形に変換する。
fn parse(args: &[Value]) -> Result<ServiceRequest, DeviceError> {
	let texts = args
		.iter()
		.map(|value| value.as_str().ok_or(DeviceError::Invalid))
		.collect::<Result<Vec<_>, _>>()?;
	let request = match texts[..] {
		["network", source] => ServiceRequest::Http(http(source)?),
		["secret", "get", key] => ServiceRequest::Secret(SecretOp::Get(key.to_owned())),
		["secret", "set", key, value] => {
			ServiceRequest::Secret(SecretOp::Set(key.to_owned(), value.to_owned()))
		}
		["secret", "remove", key] => ServiceRequest::Secret(SecretOp::Remove(key.to_owned())),
		["biometrics", reason] => ServiceRequest::Authenticate(reason.to_owned()),
		["share", title, text, url] => ServiceRequest::Share(ShareContent {
			title: title.to_owned(),
			text: text.to_owned(),
			url: url.to_owned(),
		}),
		["pickFile", kind] => ServiceRequest::PickFile(match kind {
			"any" => PickKind::Any,
			"image" => PickKind::Image,
			"text" => PickKind::Text,
			_ => return Err(DeviceError::Invalid),
		}),
		["exportFile", name, data] => {
			// 復号する前に大きさを確かめ、上限を超えるメモリを確保しない。
			if data.len() > FILE_BYTES.div_ceil(3) * 4 {
				return Err(DeviceError::TooLarge);
			}

			ServiceRequest::ExportFile {
				name: name.to_owned(),
				data: BASE64_STANDARD
					.decode(data)
					.map_err(|_| DeviceError::Invalid)?,
			}
		}
		["native", module, method, args] => {
			// 大きさを先に確かめてから、JSON として読めるかを調べる。
			if args.len() > NativeCall::args_limit(module, method) {
				return Err(DeviceError::TooLarge);
			}

			if serde_json::from_str::<Value>(args).is_err() {
				return Err(DeviceError::Invalid);
			}

			ServiceRequest::Native(NativeCall {
				module: module.to_owned(),
				method: method.to_owned(),
				args: args.to_owned(),
			})
		}
		["socket", "open", id, url] => ServiceRequest::Socket(SocketOp::Open {
			socket: socket(id)?,
			url: url.to_owned(),
		}),
		["socket", "send", id, data] => ServiceRequest::Socket(SocketOp::Send {
			socket: socket(id)?,
			data: data.to_owned(),
		}),
		["socket", "receive", id] => ServiceRequest::Socket(SocketOp::Receive {
			socket: socket(id)?,
		}),
		["socket", "close", id, code] => ServiceRequest::Socket(SocketOp::Close {
			socket: socket(id)?,
			code: code.parse().map_err(|_| DeviceError::Invalid)?,
		}),
		["readClipboard", "text"] => ServiceRequest::ReadClipboardText,
		["readClipboard", "image"] => ServiceRequest::ReadClipboardImage,
		["writeClipboardImage", data] => {
			if data.len() > FILE_BYTES.div_ceil(3) * 4 {
				return Err(DeviceError::TooLarge);
			}

			ServiceRequest::WriteClipboardImage(
				BASE64_STANDARD
					.decode(data)
					.map_err(|_| DeviceError::Invalid)?,
			)
		}
		_ => return Err(DeviceError::Invalid),
	};

	request.validate()?;
	Ok(request)
}

/// 応答を SDK が検査する一つの文字列にまとめる。`raw` の本文は base64 にする。
fn response(mut response: HttpResponse, raw: bool) -> Result<String, DeviceError> {
	let status = response.status;
	let headers = std::mem::take(&mut response.headers);
	let body = if raw {
		BASE64_STANDARD.encode(response.body)
	} else {
		response.into_text()?
	};
	let headers: Map<String, Value> = headers
		.into_iter()
		.map(|(name, value)| (name, Value::String(value)))
		.collect();

	Ok(json!({"status": status, "headers": headers, "body": body}).to_string())
}

impl Services {
	/// JS が止まったので、待っている依頼をすべて中止する。
	///
	/// WebSocket は受信の待ちを外すと、ホストが使われていない接続として閉じる。
	pub(super) fn stop(&mut self, platform: &mut impl Platform) {
		for token in std::mem::take(&mut self.pending).into_keys() {
			platform.cancel_service(token);
		}
	}

	/// 一件を受理するか、すぐに理由を返す。中止はホストにも伝え、遅い結果を捨てる。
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

		let same = self
			.pending
			.iter()
			.find_map(|(token, item)| (item.id == id).then_some(*token));

		if matches!(args, [Value::String(method)] if method == "cancel") {
			if let Some(token) = same {
				self.pending.remove(&token);
				platform.cancel_service(token);
			}

			return Ok(());
		}

		if same.is_none()
			&& let Err(error) = self.start(platform, gesture, id, args)
		{
			reply(js, platform.now(), id, Err(error))?;
		}

		Ok(())
	}

	/// 画面を開く依頼は、押下一回につき一度だけ、同時に一件に限る。
	fn start(
		&mut self,
		platform: &mut impl Platform,
		gesture: &mut Gesture,
		id: u64,
		args: &[Value],
	) -> Result<(), DeviceError> {
		let request = parse(args)?;

		if request.is_plain() && !self.allow_http {
			self.refused_http = true;
			return Err(DeviceError::Invalid);
		}

		if !platform.service_support().accepts(&request) {
			return Err(DeviceError::Unavailable);
		}

		let prompt = request.is_prompt();
		let raw = matches!(&request, ServiceRequest::Http(request) if request.raw);

		if prompt && !gesture.take_prompt() {
			return Err(DeviceError::Denied);
		}

		if self.pending.len() >= SERVICE_IN_FLIGHT
			|| self.last_token >= i64::MAX as u64
			|| (prompt && self.pending.values().any(|item| item.prompt))
		{
			return Err(DeviceError::Busy);
		}

		self.last_token += 1;
		let token = self.last_token;

		platform.start_service(token, request)?;
		self.pending.insert(token, Pending { id, prompt, raw });
		Ok(())
	}

	/// 番号の合う一件だけを完了する。中止後や重複した結果では JS を起こさない。
	pub(super) fn complete(
		&mut self,
		js: &mut impl JsEngine,
		now: Time,
		token: u64,
		result: Result<ServiceReply, DeviceError>,
	) -> Result<bool, ScriptError> {
		let Some(item) = self.pending.remove(&token) else {
			return Ok(false);
		};
		// OS 固有の機能の結果は大きさだけを確かめ、形は SDK の各機能が調べる。
		let result = result
			.and_then(|answer| match answer {
				ServiceReply::Json(text) if text.len() > NATIVE_REPLY_BYTES => {
					Err(DeviceError::TooLarge)
				}
				other => Ok(other),
			})
			.and_then(|answer| match answer {
				ServiceReply::Http(value) => response(value, item.raw).map(Some),
				other => Ok(value(other)),
			});

		reply(js, now, item.id, result)?;
		Ok(true)
	}
}

/// 通信のほかの結果を、SDK が読む文字列にする。値のない成功は None。
fn value(answer: ServiceReply) -> Option<String> {
	match answer {
		ServiceReply::Secret(value) => value,
		ServiceReply::File(file) => {
			Some(json!({"name": file.name, "data": BASE64_STANDARD.encode(file.data)}).to_string())
		}
		ServiceReply::ClipboardText(text) => text,
		ServiceReply::ClipboardImage(data) => data.map(|data| BASE64_STANDARD.encode(data)),
		ServiceReply::Json(text) => Some(text),
		// 通信は呼び出し元が、画像の取得は Engine が番号で先に受け取り、ここには来ない。
		ServiceReply::Http(_) | ServiceReply::Image(_) | ServiceReply::Done => None,
	}
}
