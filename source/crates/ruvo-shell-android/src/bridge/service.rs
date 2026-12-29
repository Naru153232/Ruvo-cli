//! 通信、機密情報、生体認証、共有の依頼を Java に渡し、結果を受け取る JNI 境界。
//!
//! 依頼と結果には秘密が含まれることがあるので、記録しない。

use base64::{Engine, prelude::BASE64_STANDARD};
use jni::errors::{Result as JniResult, ThrowRuntimeExAndDefault};
#[cfg(feature = "websocket")]
use jni::objects::JObject;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, JValue, jni_mangle, jni_sig, jni_str};
use ruvo_platform::{
	DeviceError, FILE_BYTES, HTTP_HEADER_BYTES, HTTP_IMAGE_BYTES, HTTP_RAW_BYTES, HttpResponse,
	NATIVE_REPLY_BYTES, PickKind, PickedFile, SECRET_VALUE_BYTES, SecretOp, ServiceReply,
	ServiceRequest, ServiceSupport,
};
use serde_json::{Value, json};

use super::{JavaServices, with_host};

/// RuvoView.Service の依頼の種類。並びは serviceSupport のビットとも合わせる。
const NETWORK: i32 = 0;
const SECRETS: i32 = 1;
const BIOMETRICS: i32 = 2;
const SHARE: i32 = 3;
const PICKER: i32 = 4;
const CLIPBOARD: i32 = 5;
const NATIVE: i32 = 6;

/// 端末で使える種類を調べる。許可の確認や画面は出さない。
pub(super) fn support(services: &JavaServices) -> ServiceSupport {
	let flags = services
		.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("serviceSupport"),
				jni_sig!(() -> jint),
				&[],
			)?
			.i()
		})
		.unwrap_or(0);

	ServiceSupport {
		network: flags & (1 << NETWORK) != 0,
		secrets: flags & (1 << SECRETS) != 0,
		biometrics: flags & (1 << BIOMETRICS) != 0,
		share: flags & (1 << SHARE) != 0,
		picker: flags & (1 << PICKER) != 0,
		clipboard: flags & (1 << CLIPBOARD) != 0,
		native: modules(services),
		websocket: cfg!(feature = "websocket"),
	}
}

/// アプリのソースに書かれた機能の名前。APK の中身で決まるので、一度だけ読む。
#[cfg(feature = "native")]
fn modules(services: &JavaServices) -> &'static [&'static str] {
	static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

	NAMES.get_or_init(|| {
		let text = services
			.call(|env, callbacks| {
				let names = env
					.call_method(
						callbacks,
						jni_str!("nativeModules"),
						jni_sig!(() -> java.lang.String),
						&[],
					)?
					.l()?;

				let names = env.cast_local::<JString>(names)?;

				names.try_to_string(env)
			})
			.unwrap_or_default();
		let names: Vec<String> = serde_json::from_str(&text).unwrap_or_default();

		// 起動中に一度だけ確保し、終了まで解放しない。
		names
			.into_iter()
			.map(|name| &*Box::leak(name.into_boxed_str()))
			.collect()
	})
}

/// アプリのネイティブコードを含まない構成。
#[cfg(not(feature = "native"))]
fn modules(_services: &JavaServices) -> &'static [&'static str] {
	&[]
}

/// 依頼を Java が読む JSON にする。
fn encode(request: ServiceRequest, scope: &str) -> (i32, Value) {
	match request {
		ServiceRequest::Http(request) => (
			NETWORK,
			json!({
				"method": request.method,
				"url": request.url,
				"headers": request.headers,
				"body": request.body.map(|body| BASE64_STANDARD.encode(body)),
				"raw": request.raw,
				"image": request.binary,
			}),
		),
		ServiceRequest::Secret(op) => {
			let (name, key, value) = match op {
				SecretOp::Get(key) => ("get", key, None),
				SecretOp::Set(key, value) => ("set", key, Some(value)),
				SecretOp::Remove(key) => ("remove", key, None),
			};

			(
				SECRETS,
				json!({"op": name, "key": key, "value": value, "scope": scope}),
			)
		}
		ServiceRequest::Authenticate(reason) => (BIOMETRICS, json!({ "reason": reason })),
		ServiceRequest::Share(content) => (
			SHARE,
			json!({"title": content.title, "text": content.text, "url": content.url}),
		),
		ServiceRequest::PickFile(kind) => {
			let kind = match kind {
				PickKind::Any => "any",
				PickKind::Image => "image",
				PickKind::Text => "text",
			};

			(PICKER, json!({ "kind": kind }))
		}
		#[cfg(feature = "picker")]
		ServiceRequest::ExportFile { name, data } => (
			PICKER,
			json!({"name": name, "data": BASE64_STANDARD.encode(data)}),
		),
		ServiceRequest::ReadClipboardText => (CLIPBOARD, json!({"op": "text"})),
		ServiceRequest::ReadClipboardImage => (CLIPBOARD, json!({"op": "image"})),
		#[cfg(feature = "clipboard")]
		ServiceRequest::WriteClipboardImage(data) => (
			CLIPBOARD,
			json!({"op": "write", "data": BASE64_STANDARD.encode(data)}),
		),
		#[cfg(not(feature = "clipboard"))]
		ServiceRequest::WriteClipboardImage(_) => (CLIPBOARD, Value::Null),
		// 組み込まない構成では Engine が受け付けない。
		#[cfg(not(feature = "picker"))]
		ServiceRequest::ExportFile { .. } => (PICKER, Value::Null),
		// `start` が Java に渡す前に受け持つ。
		ServiceRequest::Socket(_) => (NATIVE, Value::Null),
		ServiceRequest::Native(call) => (
			NATIVE,
			json!({"module": call.module, "method": call.method, "args": call.args}),
		),
	}
}

/// Java 側の窓口が受け付けなければ、使用中とする。
pub(super) fn start(
	services: &JavaServices,
	token: u64,
	request: ServiceRequest,
	scope: &str,
) -> Result<(), DeviceError> {
	#[cfg(feature = "websocket")]
	let request = match request {
		ServiceRequest::Socket(op) => return socket(services, token, op),
		other => other,
	};
	let (kind, request) = encode(request, scope);
	let accepted = services.call(|env, callbacks| {
		let request = env.new_string(request.to_string())?;

		env.call_method(
			callbacks,
			jni_str!("startService"),
			jni_sig!((jint, jlong, java.lang.String) -> jboolean),
			&[
				JValue::Int(kind),
				JValue::Long(token as i64),
				JValue::Object(&request),
			],
		)?
		.z()
	});

	accepted
		.ok_or(DeviceError::Io)?
		.then_some(())
		.ok_or(DeviceError::Busy)
}

/// 接続は Rust で受け持ち、結果だけを Java を通して UI スレッドに戻す。
#[cfg(feature = "websocket")]
fn socket(
	services: &JavaServices,
	token: u64,
	op: ruvo_platform::SocketOp,
) -> Result<(), DeviceError> {
	// 別のスレッドから呼ぶので、窓口への参照を依頼ごとに持つ。
	let (vm, callbacks) = services
		.call(|env, callbacks| Ok((env.get_java_vm()?, env.new_global_ref(callbacks)?)))
		.ok_or(DeviceError::Io)?;
	let target = JavaServices { vm, callbacks };

	ruvo_websocket::start(token, op, move |reply| {
		let (code, text) = match reply {
			Ok(ServiceReply::Json(text)) => (0, Some(text)),
			Ok(_) => (0, None),
			Err(error) => (failure_code(error), None),
		};

		target.call(|env, callbacks| {
			let body = match &text {
				Some(text) => JObject::from(env.byte_array_from_slice(text.as_bytes())?),
				None => JObject::null(),
			};

			env.call_method(
				callbacks,
				jni_str!("socketResult"),
				jni_sig!((jlong, jint, jboolean, [byte]) -> void),
				&[
					JValue::Long(token as i64),
					JValue::Int(code),
					JValue::Bool(text.is_some()),
					JValue::Object(&body),
				],
			)?
			.v()
		});
	})
}

/// [`failure`] の逆。
#[cfg(feature = "websocket")]
fn failure_code(error: DeviceError) -> jint {
	match error {
		DeviceError::Cancelled => 1,
		DeviceError::Denied => 2,
		DeviceError::Unavailable => 3,
		DeviceError::Timeout => 4,
		DeviceError::TooLarge => 5,
		DeviceError::Corrupt => 6,
		_ => 7,
	}
}

/// 対応する返事を受け付けなくする。
pub(super) fn cancel(services: &JavaServices, token: u64) {
	#[cfg(feature = "websocket")]
	ruvo_websocket::cancel(token);

	services.call(|env, callbacks| {
		env.call_method(
			callbacks,
			jni_str!("cancelService"),
			jni_sig!((jlong) -> void),
			&[JValue::Long(token as i64)],
		)?
		.v()
	});
}

/// RuvoView.Service の結果の番号を失敗の理由にする。
fn failure(code: jint) -> DeviceError {
	match code {
		1 => DeviceError::Cancelled,
		2 => DeviceError::Denied,
		3 => DeviceError::Unavailable,
		4 => DeviceError::Timeout,
		5 => DeviceError::TooLarge,
		6 => DeviceError::Corrupt,
		8 => DeviceError::Invalid,
		_ => DeviceError::Io,
	}
}

/// 上限を超える配列は、コピーする前に断る。null は空。
fn bytes(
	env: &mut Env,
	body: &JByteArray,
	limit: usize,
) -> JniResult<Result<Option<Vec<u8>>, DeviceError>> {
	if body.is_null() {
		return Ok(Ok(None));
	}

	if body.len(env)? > limit {
		return Ok(Err(DeviceError::TooLarge));
	}

	Ok(Ok(Some(env.convert_byte_array(body)?)))
}

/// 応答のヘッダーを名前と値の組に戻す。
fn headers(source: &str) -> Result<Vec<(String, String)>, DeviceError> {
	if source.len() > HTTP_HEADER_BYTES * 8 {
		return Err(DeviceError::TooLarge);
	}

	serde_json::from_str(source).map_err(|_| DeviceError::Corrupt)
}

/// 成功した結果を、種類ごとの形にする。
fn reply(
	env: &mut Env,
	kind: jint,
	status: jint,
	head: &JString,
	body: &JByteArray,
) -> JniResult<Result<ServiceReply, DeviceError>> {
	Ok(match kind {
		0 => {
			let head = if head.is_null() {
				"[]".to_owned()
			} else {
				head.try_to_string(env)?
			};
			let status = u16::try_from(status).unwrap_or(0);

			bytes(env, body, HTTP_RAW_BYTES)?.and_then(|body| {
				HttpResponse::new(status, headers(&head)?, body.unwrap_or_default())
					.map(ServiceReply::Http)
			})
		}
		1 => bytes(env, body, SECRET_VALUE_BYTES)?.and_then(|value| {
			value
				.map(|value| String::from_utf8(value).map_err(|_| DeviceError::Corrupt))
				.transpose()
				.map(ServiceReply::Secret)
		}),
		3 => {
			let name = if head.is_null() {
				String::new()
			} else {
				head.try_to_string(env)?
			};

			bytes(env, body, FILE_BYTES)?.map(|data| {
				ServiceReply::File(PickedFile {
					name,
					data: data.unwrap_or_default(),
				})
			})
		}
		4 => bytes(env, body, FILE_BYTES)?.and_then(|text| {
			text.map(|text| String::from_utf8(text).map_err(|_| DeviceError::Corrupt))
				.transpose()
				.map(ServiceReply::ClipboardText)
		}),
		5 => bytes(env, body, FILE_BYTES)?.map(ServiceReply::ClipboardImage),
		6 => bytes(env, body, NATIVE_REPLY_BYTES)?.and_then(|text| {
			String::from_utf8(text.unwrap_or_default())
				.map(ServiceReply::Json)
				.map_err(|_| DeviceError::Corrupt)
		}),
		7 => {
			let status = u16::try_from(status).unwrap_or(0);

			bytes(env, body, HTTP_IMAGE_BYTES)?
				.and_then(|body| ServiceReply::image(status, body.unwrap_or_default()))
		}
		_ => Ok(ServiceReply::Done),
	})
}

/// ビューを作ったスレッドだけで受け取る。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn service_result<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	token: jlong,
	code: jint,
	kind: jint,
	status: jint,
	head: JString<'a>,
	body: JByteArray<'a>,
) {
	env.with_env(|env| -> JniResult<()> {
		if token > 0 {
			let result = if code == 0 {
				reply(env, kind, status, &head, &body)?
			} else {
				Err(failure(code))
			};

			with_host(id, |host| host.service_result(token as u64, result));
		}

		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// アプリのネイティブコードが続けて送る値を、ビューを作ったスレッドで受け取る。
#[cfg(feature = "native")]
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn native_event<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	module: JString<'a>,
	name: JString<'a>,
	data: JString<'a>,
) {
	env.with_env(|env| -> JniResult<()> {
		let module = module.try_to_string(env)?;
		let name = name.try_to_string(env)?;
		let data = data.try_to_string(env)?;

		with_host(id, |host| host.native_event(&module, &name, &data));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}
