//! 音声と動画の再生を Java の MediaPlayback に頼む JNI 境界。
//!
//! 変化は Java が UI スレッドの次の処理で `Native.mediaEvent` から返す。URL とファイルの内容は
//! 記録に出さない。

#[cfg(feature = "video")]
use jni::objects::JDoubleArray;
use jni::objects::{JObject, JValue};
use jni::{jni_sig, jni_str};
use ruvo_platform::{DeviceError, MediaCommand, MediaSource};

use super::JavaServices;

/// 再生を含む構成かを調べる。
pub(super) fn available(services: &JavaServices) -> bool {
	services
		.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("supportsMedia"),
				jni_sig!(() -> jboolean),
				&[],
			)?
			.z()
		})
		.unwrap_or(false)
}

/// URL かファイルの中身を渡して、準備を始めさせる。
pub(super) fn open(
	services: &JavaServices,
	id: u64,
	source: &MediaSource,
) -> Result<(), DeviceError> {
	let accepted = services.call(|env, callbacks| {
		let none = JObject::null();
		let sig = jni_sig!((jlong, java.lang.String, [jbyte]) -> jboolean);
		let id = JValue::Long(id as i64);
		let result = match source {
			MediaSource::Url(url) => {
				let url = env.new_string(url)?;
				let args = [id, JValue::Object(&url), JValue::Object(&none)];

				env.call_method(callbacks, jni_str!("openMedia"), sig, &args)?
			}
			MediaSource::File { bytes, .. } => {
				let data = env.byte_array_from_slice(bytes)?;
				let args = [id, JValue::Object(&none), JValue::Object(&data)];

				env.call_method(callbacks, jni_str!("openMedia"), sig, &args)?
			}
		};

		result.z()
	});

	accepted
		.ok_or(DeviceError::Io)?
		.then_some(())
		.ok_or(DeviceError::Unavailable)
}

/// 描画面の上に重ねる表示の一覧を渡す。
#[cfg(feature = "video")]
pub(super) fn set_overlays(services: &JavaServices, values: &[f64]) {
	services.call(|env, callbacks| {
		let array = JDoubleArray::new(env, values.len())?;

		array.set_region(env, 0, values)?;
		env.call_method(
			callbacks,
			jni_str!("setOverlays"),
			jni_sig!(([jdouble]) -> void),
			&[JValue::Object(&array)],
		)?
		.v()
	});
}

/// 開いた再生に指示する。
pub(super) fn control(services: &JavaServices, id: u64, command: MediaCommand) {
	let (command, value) = command.encode();

	services.call(|env, callbacks| {
		env.call_method(
			callbacks,
			jni_str!("controlMedia"),
			jni_sig!((jlong, jint, jdouble) -> void),
			&[
				JValue::Long(id as i64),
				JValue::Int(command as i32),
				JValue::Double(value),
			],
		)?
		.v()
	});
}
