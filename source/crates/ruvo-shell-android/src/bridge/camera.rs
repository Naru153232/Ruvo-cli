//! 標準の撮影画面への依頼と、一枚の小さな RGBA 画像を受け取る JNI 境界。

use jni::errors::{Result as JniResult, ThrowRuntimeExAndDefault};
use jni::objects::{JByteArray, JClass};
use jni::sys::{jint, jlong};
use jni::{Env, EnvUnowned, JValue, jni_mangle, jni_sig, jni_str};
use ruvo_platform::{CameraFrame, DeviceError};

use super::{JavaServices, with_host};

/// 端末の機能を確認する。撮影や権限の申請を伴わない。
pub(super) fn available(services: &JavaServices) -> bool {
	services
		.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("supportsCamera"),
				jni_sig!(() -> jboolean),
				&[],
			)?
			.z()
		})
		.unwrap_or(false)
}

/// Java 側が OS に依頼するのは、同じ UI スレッドでこの呼び出しが終わった後。
pub(super) fn start(services: &JavaServices, token: u64) -> Result<(), DeviceError> {
	let accepted = services.call(|env, callbacks| {
		env.call_method(
			callbacks,
			jni_str!("startCapture"),
			jni_sig!((jlong) -> jboolean),
			&[JValue::Long(token as i64)],
		)?
		.z()
	});

	accepted
		.ok_or(DeviceError::Io)?
		.then_some(())
		.ok_or(DeviceError::Busy)
}

/// 画面に残った OS の操作は利用者に任せ、対応する返事だけを受け付けなくする。
pub(super) fn cancel(services: &JavaServices, token: u64) {
	services.call(|env, callbacks| {
		env.call_method(
			callbacks,
			jni_str!("cancelCapture"),
			jni_sig!((jlong) -> void),
			&[JValue::Long(token as i64)],
		)?
		.v()
	});
}

/// Java の配列を Rust へコピーする前にサイズを検査し、エラー時は画素を読み出さない。
fn result(
	env: &mut Env,
	code: jint,
	width: jint,
	height: jint,
	pixels: &JByteArray,
) -> JniResult<Result<CameraFrame, DeviceError>> {
	use DeviceError::*;

	if code != 0 {
		return Ok(Err(match code {
			1 => Cancelled,
			2 => Denied,
			3 => Unavailable,
			4 => TooLarge,
			5 => Corrupt,
			_ => Io,
		}));
	}

	if width <= 0 || height <= 0 || pixels.is_null() {
		return Ok(Err(Corrupt));
	}

	let (width, height) = (width as usize, height as usize);

	if width > CameraFrame::MAX_SIDE || height > CameraFrame::MAX_SIDE {
		return Ok(Err(TooLarge));
	}

	if pixels.len(env)? != width * height * 4 {
		return Ok(Err(Corrupt));
	}

	Ok(CameraFrame::new(
		width,
		height,
		env.convert_byte_array(pixels)?,
	))
}

/// ビューを作ったスレッドだけで照合する。Java の参照を UI イベントの外に残さない。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn capture_result<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	token: jlong,
	code: jint,
	width: jint,
	height: jint,
	pixels: JByteArray<'a>,
) {
	env.with_env(|env| -> JniResult<()> {
		if token > 0 {
			let photo = result(env, code, width, height, &pixels)?;

			with_host(id, |host| host.capture_result(token as u64, photo));
		}

		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}
