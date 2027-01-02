//! Java のポインター、キー、文字入力とリンクをホストに渡す。

use super::{floats, with_host};
use crate::host::Host;
use crate::keys;
use crate::motion::{self, Motion, Pointer, wheel};
use jni::errors::{Result, ThrowRuntimeExAndDefault};
use jni::objects::{JClass, JFloatArray, JIntArray, JString};
use jni::sys::{jboolean, jint, jlong};
use jni::{EnvUnowned, jni_mangle};
use ruvo_engine::EditCommand;
use ruvo_platform::Point;

/// 指、ペン、マウスの操作を伝える。並びは Native.java の motion と同じ。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn motion<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	header: JIntArray<'a>,
	pointers: JIntArray<'a>,
	values: JFloatArray<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let mut head = [0; 6];

		header.get_region(env, 0, &mut head)?;
		let [action, index, buttons, action_button, canceled, meta] = head;
		let mut kinds = vec![0; pointers.len(env)?];

		pointers.get_region(env, 0, &mut kinds)?;
		let mut numbers = vec![0.0; values.len(env)?];

		values.get_region(env, 0, &mut numbers)?;
		let [density, width, height, positions @ ..] = numbers.as_slice() else {
			return Ok(());
		};
		// 端末 ID と座標を一対一で対応させ、途中で欠けた入力は捨てる。
		let (kinds, tail) = kinds.as_chunks::<2>();
		let (positions, unused) = positions.as_chunks::<5>();

		if !tail.is_empty() || !unused.is_empty() || kinds.len() != positions.len() {
			return Ok(());
		}

		let pointers = kinds.iter().zip(positions);
		let motion = Motion {
			action,
			index: usize::try_from(index).unwrap_or(usize::MAX),
			buttons,
			action_button,
			canceled: canceled != 0,
			modifiers: keys::modifiers(meta),
			density: *density,
			size: (*width, *height),
			pointers: pointers
				.map(|(kind, position)| Pointer {
					id: kind[0],
					tool: kind[1],
					x: position[0],
					y: position[1],
					pen: motion::pen(kind[1], position[2], position[3], position[4]),
				})
				.collect(),
		};

		with_host(id, |host| host.motion(&motion));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// OS の部品に触れて動いた指を、後ろの操作に使うかを返す。並びは倍率、触れ始め、今の位置。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn take_control<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	values: JFloatArray<'a>,
) -> jboolean {
	env.with_env(|env| -> Result<jboolean> {
		let [density, start_x, start_y, x, y] = floats(env, &values)?;

		if density <= 0.0 {
			return Ok(false);
		}

		let point = |x: f32, y: f32| Point {
			x: x / density,
			y: y / density,
		};
		let taken = with_host(id, |host| {
			host.take_control(point(start_x, start_y), point(x, y))
		});

		Ok(taken.unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// ホイールの回転を伝え、使ったかを返す。並びは位置、回転、1回転の長さ、倍率。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn scroll<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	values: JFloatArray<'a>,
) -> jboolean {
	env.with_env(|env| -> Result<jboolean> {
		let [x, y, h, v, factor_x, factor_y, density] = floats(env, &values)?;
		let event = wheel((x, y), (h, v), (factor_x, factor_y), density);

		Ok(with_host(id, |host| host.wheel(event)).unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 物理キーを伝え、使ったかを返す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn key<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	key_code: jint,
	unicode: jint,
	meta: jint,
	down: jboolean,
	repeat: jint,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> {
		let used = keys::event(key_code, unicode, meta, down, repeat)
			.and_then(|event| with_host(id, |host| host.key(event, unicode)));

		Ok(used.unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 戻る操作を伝え、アプリが使ったかを返す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn go_back<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> { Ok(with_host(id, Host::go_back).unwrap_or(false)) })
		.resolve::<ThrowRuntimeExAndDefault>()
}

/// 編集メニューの命令を行い、編集中の欄があったかを返す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn edit<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	command: jint,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> {
		let command = match command {
			0 => EditCommand::SelectAll,
			1 => EditCommand::Copy,
			2 => EditCommand::Cut,
			3 => EditCommand::Paste,
			4 => EditCommand::Undo,
			5 => EditCommand::Redo,
			_ => return Ok(false),
		};

		Ok(with_host(id, |host| host.edit(command)).unwrap_or(false))
	})
	.resolve::<ThrowRuntimeExAndDefault>()
}

/// 文字を確定する。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn commit_text<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	text: JString<'a>,
	cursor: jint,
) {
	env.with_env(|env| -> Result<()> {
		let text = text.try_to_string(env)?;

		with_host(id, |host| {
			host.ime(|ime, engine| ime.commit(engine, &text, cursor));
		});
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 変換中の文字を設定する。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn compose_text<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	text: JString<'a>,
	cursor: jint,
) {
	env.with_env(|env| -> Result<()> {
		let text = text.try_to_string(env)?;

		with_host(id, |host| {
			host.ime(|ime, engine| ime.compose(engine, &text, cursor));
		});
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 重ねた部品の、文字の値が変わったことを伝える。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn control_text<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	node: jlong,
	text: JString<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let text = text.try_to_string(env)?;

		with_host(id, |host| {
			host.control_event(node as u64, ruvo_platform::ControlEvent::Text(text));
		});
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 警告かメニューへの答えを伝える。`button` は、選ばずに閉じたら負の数。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn dialog_answer<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	dialog: jlong,
	button: jint,
	text: JString<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let text = text.try_to_string(env)?;

		with_host(id, |host| {
			host.answer_dialog(dialog as u32, usize::try_from(button).ok(), text);
		});
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// アプリを開いたリンクを伝える。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn open_link<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	url: JString<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let url = url.try_to_string(env)?;

		with_host(id, |host| host.open_link(&url));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 利用者が押した通知を伝える。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn open_notification<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	notification: JString<'a>,
	link: JString<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let notification = notification.try_to_string(env)?;
		let link = link.try_to_string(env)?;

		with_host(id, |host| host.open_notification(&notification, &link));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// このビューが持つ通知予約の応答を UI スレッドで完了する。
#[cfg(feature = "notifications")]
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn scheduled_notifications<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	token: jlong,
	items: JString<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let items = items.try_to_string(env)?;

		with_host(id, |host| host.scheduled_notifications(token, &items));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}
