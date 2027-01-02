//! ホストを作成し、起動に失敗した場合は Java に理由を返す。

use super::{HOSTS, JavaServices, LAST_ID, metrics, write_log};
use crate::host::Host;
#[cfg(not(feature = "development"))]
use crate::startup;
#[cfg(not(feature = "development"))]
use jni::errors::ThrowRuntimeExAndDefault;
use jni::errors::{Error, Result};
#[cfg(feature = "development")]
use jni::jni_sig;
#[cfg(not(feature = "development"))]
use jni::objects::JByteArray;
use jni::objects::{JClass, JFloatArray, JObject, JString};
use jni::sys::{jboolean, jlong};
use jni::{Env, EnvUnowned, jni_mangle, jni_str};
use ruvo_platform::{LogLevel, msg};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;

/// panic の場所を logcat に出す。Android では標準エラー出力が捨てられる。
fn install_panic_hook() {
	static INSTALLED: Once = Once::new();
	INSTALLED.call_once(|| {
		std::panic::set_hook(Box::new(|info| {
			write_log(LogLevel::Error, &msg!("error.internal", info));
		}));
	});
}

#[cfg(feature = "development")]
/// ホストを作り、番号を返す。失敗したら、理由を持つ RuntimeException を投げる。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn create<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	callbacks: JObject<'a>,
	config: JString<'a>,
	values: JFloatArray<'a>,
	dark: jboolean,
	reduced_motion: jboolean,
	language: JString<'a>,
) -> jlong {
	env.with_env(|env| -> std::result::Result<jlong, CreateError> {
		install_panic_hook();
		let metrics = metrics(env, &values, dark, reduced_motion)?;
		let config = match config.is_null() {
			true => None,
			false => Some(config.try_to_string(env)?),
		};
		let language = language.try_to_string(env)?;
		let vm = env.get_java_vm()?;
		let services = Rc::new(JavaServices {
			vm: vm.clone(),
			callbacks: env.new_global_ref(&callbacks)?,
		});
		let notifier = JavaServices {
			vm,
			callbacks: env.new_global_ref(&callbacks)?,
		};
		// 通信用のスレッドから呼ばれる。Java 側が UI スレッドに渡し直す。
		let notify = move || {
			notifier.call(|env, callbacks| {
				let name = jni_str!("onServerEvent");

				env.call_method(callbacks, name, jni_sig!(() -> void), &[])?;
				Ok(())
			});
		};
		let host = Host::new(services, config.as_deref(), &metrics, &language, notify)?;

		Ok(register(host))
	})
	.resolve::<ThrowText>()
}

/// 作成したホストをこの UI スレッドに登録し、Java 側には番号だけを渡す。
fn register(host: Host) -> jlong {
	let id = LAST_ID.get() + 1;

	LAST_ID.set(id);
	HOSTS.with_borrow_mut(|hosts| hosts.insert(id, Rc::new(RefCell::new(host))));
	id
}

/// 画面の大きさが決まる前に、JS の評価とフォントの検索を別のスレッドで始める。どのスレッドから呼んでもよい。
///
/// 失敗は伝えない。次の [`create_app`] が同じ内容を読み直し、理由を返す。
#[cfg(not(feature = "development"))]
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn prepare_app<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	script: JByteArray<'a>,
	resources: JByteArray<'a>,
	memory_class: jni::sys::jint,
) {
	env.with_env(|env| -> Result<()> {
		install_panic_hook();
		let script = env.convert_byte_array(script)?;
		let resources = env.convert_byte_array(resources)?;

		if let Ok(script) = String::from_utf8(script) {
			startup::begin_with_limits(script, &resources, crate::host::js_limits(memory_class));
		}

		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// APK の assets から読み込んだ内容で起動する。開発用の設定や通知は受け取らない。
///
/// [`prepare_app`] の結果があれば使い、なければここで評価する。
#[cfg(not(feature = "development"))]
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn create_app<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	callbacks: JObject<'a>,
	script: JByteArray<'a>,
	resources: JByteArray<'a>,
	values: JFloatArray<'a>,
	dark: jboolean,
	reduced_motion: jboolean,
	language: JString<'a>,
) -> jlong {
	env.with_env(|env| -> std::result::Result<jlong, CreateError> {
		install_panic_hook();
		let metrics = metrics(env, &values, dark, reduced_motion)?;
		let language = language.try_to_string(env)?;
		let services = Rc::new(JavaServices {
			vm: env.get_java_vm()?,
			callbacks: env.new_global_ref(&callbacks)?,
		});

		if let Some(parts) = startup::take() {
			let host = Host::from_parts(services, &metrics, &language, parts)?;

			return Ok(register(host));
		}

		let script = String::from_utf8(env.convert_byte_array(script)?)
			.map_err(|_| CreateError(msg!("app.bad_encoding").to_owned()))?;
		let resources = env.convert_byte_array(resources)?;
		let host = Host::from_files(services, &metrics, &language, &script, &resources)?;

		Ok(register(host))
	})
	.resolve::<ThrowText>()
}

/// ホストを作れない理由。画面に表示する文になる。
struct CreateError(String);

impl From<Error> for CreateError {
	/// JNI の失敗を文にする。
	fn from(error: Error) -> Self {
		Self(error.to_string())
	}
}

impl From<String> for CreateError {
	/// ホストが返した理由をそのまま使う。
	fn from(error: String) -> Self {
		Self(error)
	}
}

/// 理由の文をそのまま RuntimeException にする。
struct ThrowText;

impl jni::errors::ErrorPolicy<jlong, CreateError> for ThrowText {
	type Captures<'unowned: 'method, 'method> = ();

	/// 理由を例外にして投げる。
	fn on_error<'unowned: 'method, 'method>(
		env: &mut Env<'unowned>,
		_captures: &mut (),
		error: CreateError,
	) -> Result<jlong> {
		let message = jni::strings::JNIString::new(error.0);
		// 投げることに成功しても Err が返るので、結果は使わない。
		let _ = env.throw_new(jni_str!("java/lang/RuntimeException"), message);

		Ok(0)
	}

	/// panic を例外にして投げる。内容は panic の処理が logcat に出している。
	fn on_panic<'unowned: 'method, 'method>(
		env: &mut Env<'unowned>,
		captures: &mut (),
		_payload: Box<dyn std::any::Any + Send>,
	) -> Result<jlong> {
		Self::on_error(
			env,
			captures,
			CreateError(msg!("engine.start_internal").to_owned()),
		)
	}
}
