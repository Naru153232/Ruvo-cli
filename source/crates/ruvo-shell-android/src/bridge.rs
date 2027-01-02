//! Java の Native クラスから呼ばれる JNI の入口。
//!
//! 主な機能
//! - Java に渡す番号と [`Host`] の対応
//! - 引数と戻り値の変換
//! - Java のクリップボードと、UI スレッドへの通知の呼び出し
//!
//! Java にはポインターではなく番号を渡す。知らない番号や、作ったのと別のスレッドからの
//! 呼び出しは、何もせずに戻る。panic は Java の例外になり、JNI の境界を越えない。

use ruvo_platform::msg;
mod accessibility;
mod callbacks;
#[cfg(feature = "camera")]
mod camera;
mod create;
mod input;
#[cfg(feature = "media")]
mod media;
#[cfg(feature = "services")]
mod service;

use crate::host::Host;
use crate::services::Surface;
use crate::viewport::WindowMetrics;
use jni::errors::{Error, Result, ThrowRuntimeExAndDefault};
use jni::objects::{JClass, JFloatArray, JObject};
use jni::refs::Global;
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned, JavaVM, jni_mangle};
use ruvo_platform::{ControlEvent, Fold, Lifecycle, LogLevel, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Java の HostCallbacks への参照。
type Callbacks = Global<JObject<'static>>;

thread_local! {
	/// 動いているホスト。UI スレッドにだけある。
	static HOSTS: RefCell<HashMap<jlong, Rc<RefCell<Host>>>> = RefCell::default();
	/// 最後に渡した番号。0 は「なし」を表す。
	static LAST_ID: Cell<jlong> = const { Cell::new(0) };
}

/// 番号のホストに処理をさせる。ホストがないか、既に処理中なら `None`。
fn with_host<R>(id: jlong, action: impl FnOnce(&mut Host) -> R) -> Option<R> {
	let host = HOSTS.with_borrow(|hosts| hosts.get(&id).cloned())?;
	let mut host = host.try_borrow_mut().ok()?;

	Some(action(&mut host))
}

/// 記録を出す。Android 以外（テスト）では標準エラー出力に書く。
fn write_log(level: LogLevel, message: &str) {
	#[cfg(target_os = "android")]
	crate::window::log(level, message);
	#[cfg(not(target_os = "android"))]
	eprintln!("[{level:?}] {message}");
}

/// Java を通して OS の機能を使う。
struct JavaServices {
	vm: JavaVM,
	callbacks: Callbacks,
}

impl JavaServices {
	/// Java のメソッドを呼ぶ。例外は記録して捨て、`None` を返す。
	fn call<R>(&self, action: impl FnOnce(&mut Env, &JObject<'static>) -> Result<R>) -> Option<R> {
		let result = self
			.vm
			.attach_current_thread(|env| action(env, self.callbacks.as_ref()));

		result
			.inspect_err(|error: &Error| {
				write_log(LogLevel::Error, &msg!("java.call", error));
			})
			.ok()
	}
}

/// 配列をすべて読む。
fn floats<const N: usize>(env: &Env, array: &JFloatArray) -> Result<[f32; N]> {
	let mut values = [0.0; N];

	array.get_region(env, 0, &mut values)?;
	Ok(values)
}

/// ウィンドウの状態を読む。並びは Native.java の metrics と同じ。
fn metrics(
	env: &Env,
	array: &JFloatArray,
	dark: jboolean,
	reduced_motion: jboolean,
) -> Result<WindowMetrics> {
	let [
		width,
		height,
		density,
		left,
		top,
		right,
		bottom,
		ime_bottom,
		font_scale,
		high_contrast,
		fold_left,
		fold_top,
		fold_width,
		fold_height,
		fold_state,
		fold_separating,
	] = floats(env, array)?;

	let fold = (fold_state != 0.0).then_some(Fold {
		bounds: Rect {
			x: fold_left,
			y: fold_top,
			width: fold_width,
			height: fold_height,
		},
		half_opened: fold_state == 2.0,
		separating: fold_separating != 0.0,
	});

	Ok(WindowMetrics {
		width,
		height,
		density,
		bars: [left, top, right, bottom],
		ime_bottom,
		font_scale,
		dark,
		reduced_motion,
		high_contrast: high_contrast != 0.0,
		fold,
	})
}

/// 値を返さず、JNI も使わない入口をまとめて定義する。
macro_rules! simple_entries {
	($($(#[$doc:meta])* fn $name:ident($($arg:ident: $kind:ty),*) |$host:ident| $body:expr;)*) => {
		$(
			$(#[$doc])*
			#[jni_mangle("dev.ruvo.shell.Native")]
			pub extern "system" fn $name<'a>(
				mut env: EnvUnowned<'a>,
				_class: JClass<'a>,
				id: jlong,
				$($arg: $kind),*
			) {
				env.with_env(|_| -> Result<()> {
					with_host(id, |$host| { $body; });
					Ok(())
				})
				.resolve::<ThrowRuntimeExAndDefault>()
			}
		)*
	};
}

simple_entries! {
	/// 開発サーバーから届いたものを処理する。
	#[cfg(feature = "development")]
	fn receive() |host| host.receive_pending();
	/// 位置情報の応答を UI スレッドで同じアプリに一度だけ渡す。
	#[cfg(feature = "location")]
	fn location_result(token: jlong, code: jint, latitude: f64, longitude: f64,
		accuracy: f64, timestamp: jlong) |host| host.location_result(
			token, code, latitude, longitude, accuracy, timestamp
		);
	/// 再生の変化を、同じビューの Engine に渡す。
	#[cfg(feature = "media")]
	fn media_event(media: jlong, kind: jint, value: f64, width: jint, height: jint) |host| {
		host.media_event(media, kind, value, width, height)
	};
	/// 許可画面や投稿の結果を同じビューに属する Engine だけに伝える。
	#[cfg(feature = "notifications")]
	fn notification_result(token: jlong, code: jint) |host| host.notification_result(token, code);
	/// アプリの状態を伝える。
	fn lifecycle(state: jint) |host| host.lifecycle(match state {
		0 => Lifecycle::Active,
		1 => Lifecycle::Inactive,
		_ => Lifecycle::Background,
	});
	/// ウィンドウのフォーカスを伝える。
	fn window_focus(focused: jboolean) |host| host.window_focus(focused);
	/// 頼まれていた時刻になったことを伝える。
	fn wake() |host| host.wake();
	/// 重ねた部品を利用者が動かした。
	fn control_event(node: jlong, phase: jint, value: f32) |host| {
		host.control_event(node as u64, match phase {
			0 => ControlEvent::Start,
			1 => ControlEvent::Change(value),
			_ => ControlEvent::End,
		})
	};
	/// 重ねた部品が、文字の入力を受け始めたか、受け終えた。
	fn control_focus(node: jlong, focused: jboolean) |host| {
		host.control_focus(node as u64, focused)
	};
	/// OS が求める画面を描き直す。
	fn draw() |host| host.draw();
	/// メモリの不足を伝える。
	fn trim_memory(level: jint) |host| host.trim_memory(level);
	/// 画面のキーボードの改行キーか実行キーを伝える。
	fn enter() |host| host.enter();
	/// 確定済みの範囲を変換中に戻す。
	fn set_composing_region(start: jint, end: jint) |host| {
		host.ime(|ime, engine| ime.set_region(engine, start, end))
	};
	/// 変換を確定する。
	fn finish_composing() |host| host.ime(|ime, engine| ime.finish(engine));
	/// 選択範囲を変える。
	fn set_selection(start: jint, end: jint) |host| {
		host.ime(|ime, engine| ime.select(engine, start, end))
	};
	/// キャレットの前後を消す。
	fn delete_surrounding(before: jint, after: jint, code_points: jboolean) |host| {
		host.ime(|ime, engine| ime.delete_surrounding(engine, before, after, code_points))
	};
}

/// 予約された画面を進め、部品と読み上げ情報を更新するか返す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn draw_frame<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
) -> jboolean {
	env.with_env(|_| -> Result<jboolean> { Ok(with_host(id, Host::draw_frame).unwrap_or(false)) })
		.resolve::<ThrowRuntimeExAndDefault>()
}

/// ホストを終わらせ、通信と描画面を手放す。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn destroy<'a>(mut env: EnvUnowned<'a>, _class: JClass<'a>, id: jlong) {
	env.with_env(|_| -> Result<()> {
		let host = HOSTS.with_borrow_mut(|hosts| hosts.remove(&id));

		// 一覧を借りたまま破棄しないよう、取り出してから落とす。
		drop(host);
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 画面の状態を伝える。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn resize<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	values: JFloatArray<'a>,
	dark: jboolean,
	reduced_motion: jboolean,
) {
	env.with_env(|env| -> Result<()> {
		let metrics = metrics(env, &values, dark, reduced_motion)?;

		with_host(id, |host| host.resize(&metrics));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// 描画面を渡す。null は、OS に返すことを表す。戻った後は前の描画面に触れない。
#[jni_mangle("dev.ruvo.shell.Native")]
pub extern "system" fn surface<'a>(
	mut env: EnvUnowned<'a>,
	_class: JClass<'a>,
	id: jlong,
	surface: JObject<'a>,
) {
	env.with_env(|env| -> Result<()> {
		let window = match surface.is_null() {
			true => None,
			false => window(env, &surface),
		};

		with_host(id, |host| host.set_surface(window));
		Ok(())
	})
	.resolve::<ThrowRuntimeExAndDefault>();
}

/// Surface から描画面を作る。
#[cfg(target_os = "android")]
fn window(env: &Env, surface: &JObject) -> Option<Box<dyn Surface>> {
	// SAFETY: env は今のスレッドのもので、surface は呼び出し元が渡した有効な参照である。
	// Native.java がこの引数の型を android.view.Surface に限定している。
	let window = unsafe { crate::window::Window::from_surface(env.get_raw(), surface.as_raw()) };

	Some(Box::new(window?))
}

/// 画素を捨てる描画面。Android 以外の JVM で、描画までの流れを試験するために使う。
#[cfg(not(target_os = "android"))]
struct Discard;

#[cfg(not(target_os = "android"))]
impl Surface for Discard {
	/// 何もしない。
	fn present(
		&mut self,
		_frame: ruvo_render_cpu::Frame<'_>,
	) -> std::result::Result<(), ruvo_platform::RenderError> {
		Ok(())
	}
}

/// Android 以外では、画素を捨てる描画面を返す。
#[cfg(not(target_os = "android"))]
fn window(_env: &Env, _surface: &JObject) -> Option<Box<dyn Surface>> {
	Some(Box::new(Discard))
}
