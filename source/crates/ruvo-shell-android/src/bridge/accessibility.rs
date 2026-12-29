//! 編集状態や読み上げ情報を返し、選択と支援技術の操作を受け取る。

use super::with_host;
use crate::output::ENCODED_SIZE;
use jni::errors::{Result, ThrowRuntimeExAndDefault};
use jni::objects::{JClass, JFloatArray, JIntArray, JString};
use jni::sys::{jboolean, jfloat, jlong};
use jni::{EnvUnowned, jni_mangle};
use ruvo_engine::SelectionEnd;

/// 編集中の欄の文字を返し、範囲を `ranges` に書く。編集中でなければ null。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn text<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	ranges: JIntArray<'a>,
) -> JString<'a> {
	env.with_env(|env| -> Result<JString<'a>> {
		let Some((text, values)) = with_host(id, |host| host.text_state()).flatten() else {
			return Ok(JString::null());
		};

		ranges.set_region(env, 0, &values)?;
		env.new_string(text)
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// Java 側に頼むことを取り出し、`output` に書く。ホストがなければすべて 0 にする。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn take_output<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	output: JIntArray<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let values = with_host(id, |host| host.take_output().encode());

		output.set_region(env, 0, &values.unwrap_or([0; ENCODED_SIZE]))
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 画面の代わりに表示する説明を返す。なければ null。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn status<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
) -> JString<'a> {
	env.with_env(|env| -> Result<JString<'a>> {
		let status = with_host(id, |host| host.status().map(str::to_owned)).flatten();

		status.map_or(Ok(JString::null()), |text| env.new_string(text))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 表示中の要素を公開する。終了後に一覧を求められたときは null を返す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn semantics<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
) -> JString<'a> {
	env.with_env(|env| -> Result<JString<'a>> {
		with_host(id, |host| host.accessibility())
			.map_or(Ok(JString::null()), |json| env.new_string(json))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// TalkBack などから届いた操作を、指定したホストが現在も持つ要素にだけ渡す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn activate<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	node: jlong,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> {
		Ok(with_host(id, |host| host.activate(node as u64)).unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 支援技術が文字を設定する入力欄の編集を始める。古い要素なら `false`。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn start_editing<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	node: jlong,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> {
		Ok(with_host(id, |host| host.start_editing(node as u64)).unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 入力欄の外で選んだ文字の両端を `area` に書く。選んでいなければ false。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn text_selection<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	area: JFloatArray<'a>,
) -> jboolean {
	env.with_env(|env| -> Result<jboolean> {
		let Some(values) = with_host(id, |host| host.text_selection()).flatten() else {
			return Ok(false);
		};

		area.set_region(env, 0, &values)?;

		Ok(true)
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 編集中の欄のキャレットの位置を `area` に書く。編集中でなければ 0 にする。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn caret<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	area: JFloatArray<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let values = with_host(id, |host| host.caret()).flatten();

		area.set_region(env, 0, &values.unwrap_or_default())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 選択範囲のつまみを動かし始める。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn hold_selection<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	start: jboolean,
) {
	let end = if start {
		SelectionEnd::Start
	} else {
		SelectionEnd::End
	};

	env.with_env(|_| -> Result<()> {
		with_host(id, |host| host.hold_selection(end));

		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 動かしているつまみの位置を伝える。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn extend_selection<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	x: jfloat,
	y: jfloat,
) {
	env.with_env(|_| -> Result<()> {
		with_host(id, |host| host.extend_selection(x, y));

		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 入力欄の外の選択をやめる。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn clear_selection<'a>(mut env: EnvUnowned<'a>, _class: JClass<'a>, id: jlong) {
	env.with_env(|_| -> Result<()> {
		with_host(id, |host| host.clear_selection());

		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 支援技術の増減の操作を、指定したホストが現在も持つスライダーにだけ渡す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn adjust<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	node: jlong,
	increase: jboolean,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> {
		let adjusted = with_host(id, |host| host.adjust(node as u64, increase));

		Ok(adjusted.unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 支援技術の開閉の操作を、指定したホストが現在も持つ要素にだけ渡す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn expand<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	node: jlong,
	open: jboolean,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> {
		let changed = with_host(id, |host| host.expand(node as u64, open));

		Ok(changed.unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// アプリが用意した支援技術の操作を伝える。古い要素や、ない名前なら `false`。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn accessibility_action<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	node: jlong,
	name: JString<'a>,
) -> jboolean {
	env.with_env(|env| -> Result<jboolean> {
		let name = name.try_to_string(env)?;
		let handled = with_host(id, |host| host.accessibility_action(node as u64, &name));

		Ok(handled.unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}
