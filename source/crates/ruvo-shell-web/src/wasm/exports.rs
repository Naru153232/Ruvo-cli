//! ブラウザ側の JS が呼ぶ関数。
//!
//! 文字列の引数は、`ruvo_alloc` で確保した領域の番地と長さで受け取り、この側で解放する。
//! panic は WebAssembly の停止になる。ブラウザ側はそれを捉え、以後の呼び出しをやめる。

use ruvo_platform::msg;
use std::cell::RefCell;

use ruvo_engine::{Motion, SelectionEnd};
use ruvo_platform::{
	ColorScheme, Event, Insets, KeyEvent, Lifecycle, Modifiers, PenInput, Point, PointerButton,
	PointerEvent, PointerKind, PointerPhase, Size, TextSelection, Viewport, WheelEvent,
};

use super::app::App;
use super::ffi;
use crate::edit::EditState;

thread_local! {
	static APP: RefCell<Option<App>> = const { RefCell::new(None) };
	/// 次に使う画面の値。引数が多いため、開始と変更の前に別に受け取る。
	static VIEWPORT: RefCell<Viewport> = RefCell::new(Viewport::new(0.0, 0.0, 1.0));
}

/// アプリに処理をさせ、終わってから入力欄の変化をブラウザに反映する。
pub(super) fn with_app<R: Default>(force_text_input: bool, work: impl FnOnce(&mut App) -> R) -> R {
	let (result, update, selection) = APP.with(|slot| {
		// Engine の処理中に同期で届いたイベントは、二重に借用できないので捨てる。
		let Ok(mut slot) = slot.try_borrow_mut() else {
			ffi::log(2, msg!("engine.event_ignored"));
			return (R::default(), None, None);
		};
		let Some(app) = slot.as_mut() else {
			return (R::default(), None, None);
		};
		let result = work(app);

		(
			result,
			app.take_text_input_update(force_text_input),
			app.take_text_selection(),
		)
	});

	if let Some(update) = update {
		update.apply();
	}

	match selection {
		Some(Some(TextSelection { start, end })) => {
			ffi::text_selection(&[start.x, start.y, start.height, end.x, end.y, end.height]);
		}
		Some(None) => ffi::text_selection(&[]),
		None => {}
	}

	result
}

/// 文字列を渡すための領域を確保する。
#[unsafe(no_mangle)]
extern "C" fn ruvo_alloc(len: usize) -> *mut u8 {
	ffi::allocate(len)
}

/// 呼び出し中のブラウザ側の関数の戻り値を受け取る。
///
/// # Safety
/// `text` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_set_result(text: *mut u8, len: usize) {
	// SAFETY: 呼び出し条件と同じ。
	ffi::set_result(unsafe { ffi::take_string(text, len) });
}

/// ブラウザーの言語を受け取る。`ruvo_start` より先に呼ぶ。
///
/// # Safety
/// `text` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_language(text: *mut u8, len: usize) {
	// SAFETY: 呼び出し条件と同じ。
	let language = unsafe { ffi::take_string(text, len) };

	ruvo_platform::message::set_language(&language);
}

/// Engine を始める。先に `ruvo_viewport` を呼ぶこと。成功したら1を返す。
///
/// # Safety
/// `initial` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_start(initial: *mut u8, len: usize) -> u32 {
	std::panic::set_hook(Box::new(|info| {
		ffi::log(3, &info.to_string());
		ffi::diagnostic(&msg!("engine.stopped", info));
	}));
	// SAFETY: 呼び出し条件と同じ。
	let initial = unsafe { ffi::take_string(initial, len) };

	// 二度目の起動では入力領域だけ解放して、動作中のアプリを維持する。
	if APP.with(|slot| slot.try_borrow().map_or(true, |app| app.is_some())) {
		return 0;
	}

	match App::new(initial, VIEWPORT.with_borrow(|viewport| *viewport)) {
		Ok(app) => {
			APP.set(Some(app));
			ffi::request_frame();
			1
		}
		Err(error) => {
			ffi::diagnostic(&msg!("engine.start_web", error.message));
			0
		}
	}
}

/// 画面の値を受け取る。開始後なら、その場で描き直す。
#[unsafe(no_mangle)]
#[allow(
	clippy::too_many_arguments,
	reason = "WebAssembly の境界では構造体を渡せない"
)]
extern "C" fn ruvo_viewport(
	width: f32,
	height: f32,
	scale: f32,
	top: f32,
	right: f32,
	bottom: f32,
	left: f32,
	keyboard_height: f32,
	font_scale: f32,
	is_dark: u32,
	reduced_motion: u32,
	high_contrast: u32,
	reduced_transparency: u32,
	is_touch: u32,
) {
	let viewport = Viewport {
		width,
		height,
		scale,
		safe_area: Insets {
			top,
			right,
			bottom,
			left,
		},
		keyboard_height,
		color_scheme: if is_dark != 0 {
			ColorScheme::Dark
		} else {
			ColorScheme::Light
		},
		reduced_motion: reduced_motion != 0,
		font_scale,
		high_contrast: high_contrast != 0,
		reduced_transparency: reduced_transparency != 0,
		touch: is_touch != 0,
		// 折り目の位置はまだ受け取らない。
		fold: None,
	};

	VIEWPORT.set(viewport);
	with_app(false, |app| app.set_viewport(viewport));
}

/// ブラウザが描画面の中身を失い、また描けるようになった。
#[unsafe(no_mangle)]
extern "C" fn ruvo_redraw() {
	with_app(false, |app| app.redraw());
}

/// 開発サーバーに接続した。
///
/// # Safety
/// `token` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[cfg(not(feature = "packaged"))]
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_connected(token: *mut u8, len: usize) {
	// SAFETY: 呼び出し条件と同じ。
	let token = unsafe { ffi::take_string(token, len) };

	with_app(false, |app| app.connected(token));
}

/// 開発サーバーからメッセージが届いた。
///
/// # Safety
/// `text` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[cfg(not(feature = "packaged"))]
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_message(text: *mut u8, len: usize) {
	// SAFETY: 呼び出し条件と同じ。
	let text = unsafe { ffi::take_string(text, len) };

	with_app(false, |app| app.receive(&text));
}

/// 支援技術からの押下。ID は下位・上位各 32 ビットを結合して復元する。
#[unsafe(no_mangle)]
extern "C" fn ruvo_activate(low: u32, high: u32) -> u32 {
	let id = u64::from(low) | (u64::from(high) << 32);

	with_app(true, |app| u32::from(app.activate(id)))
}

/// 支援技術からスライダーを1段階動かす。増やすなら `increase` は0以外。
#[unsafe(no_mangle)]
extern "C" fn ruvo_adjust(low: u32, high: u32, increase: u32) {
	let id = u64::from(low) | (u64::from(high) << 32);

	with_app(false, |app| app.adjust(id, increase != 0));
}

/// 次の画面更新の時刻になった。
#[unsafe(no_mangle)]
extern "C" fn ruvo_frame() {
	with_app(false, App::draw);
}

/// スクロールが落ち着いたので、後に回した読み上げ情報を渡す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_semantics() {
	with_app(false, App::publish_semantics);
}

/// 頼んだ時刻になった、または JS が Engine の外で画面を変えた。
#[unsafe(no_mangle)]
extern "C" fn ruvo_wake() {
	with_app(false, |app| app.handle(Event::Wake));
}

/// 登録したフォントの準備が、後から終わった。
#[unsafe(no_mangle)]
extern "C" fn ruvo_fonts_loaded() {
	with_app(false, App::fonts_loaded);
}

/// タブが見えるようになった、または隠れた。
#[unsafe(no_mangle)]
extern "C" fn ruvo_lifecycle(is_visible: u32) {
	let state = if is_visible != 0 {
		Lifecycle::Active
	} else {
		Lifecycle::Background
	};

	with_app(false, |app| app.handle(Event::Lifecycle(state)));
}

/// ページがキーボード入力を受けられるようになった、または失った。
#[unsafe(no_mangle)]
extern "C" fn ruvo_focus(is_focused: u32) {
	with_app(false, |app| app.handle(Event::WindowFocus(is_focused != 0)));
}

/// 修飾キーのビット和を読む。
fn modifiers(bits: u32) -> Modifiers {
	Modifiers {
		shift: bits & 1 != 0,
		ctrl: bits & 2 != 0,
		alt: bits & 4 != 0,
		meta: bits & 8 != 0,
	}
}

/// ポインターが動いた。番号の意味は `web/pointer-input.js` と一致させること。
#[unsafe(no_mangle)]
extern "C" fn ruvo_pointer(
	phase: u32,
	id: f64,
	kind: u32,
	x: f32,
	y: f32,
	button: i32,
	modifier_bits: u32,
	pressure: f32,
	tilt_x: f32,
	tilt_y: f32,
) {
	let phase = match phase {
		0 => PointerPhase::Down,
		1 => PointerPhase::Move,
		2 => PointerPhase::Up,
		3 => PointerPhase::Cancel,
		_ => PointerPhase::Leave,
	};
	let kind = match kind {
		1 => PointerKind::Touch,
		2 => PointerKind::Pen,
		_ => PointerKind::Mouse,
	};
	let button = match button {
		1 => PointerButton::Middle,
		2 => PointerButton::Secondary,
		_ => PointerButton::Primary,
	};
	let event = PointerEvent {
		id: id as u64,
		kind,
		phase,
		x,
		y,
		button,
		modifiers: modifiers(modifier_bits),
		pen: PenInput {
			pressure,
			tilt_x,
			tilt_y,
		},
	};
	// 入力欄を押したら、戻る前にブラウザの入力欄へフォーカスする。
	// キーボードを閉じた後に同じ欄をもう一度押したときも、入力を再開する。
	let is_up = phase == PointerPhase::Up;

	with_app(is_up, |app| {
		app.handle(Event::Pointer(event));

		if is_up {
			app.prepare_text_input();
		}
	});
}

/// 最後の右クリックで、アプリがメニューを開いていれば1を返す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_menu_used() -> u32 {
	with_app(false, |app| app.context_menu_used()).into()
}

/// ホイールが動いた。
#[unsafe(no_mangle)]
extern "C" fn ruvo_wheel(x: f32, y: f32, delta_x: f32, delta_y: f32) {
	let event = WheelEvent {
		x,
		y,
		delta_x,
		delta_y,
	};

	with_app(false, |app| app.handle(Event::Wheel(event)));
}

/// ブラウザに任せたスクロールが動いた。
#[unsafe(no_mangle)]
extern "C" fn ruvo_native_scroll(top: f32) {
	with_app(false, |app| app.native_scroll(top));
}

/// ブラウザに任せた面のホイールを、Engine が受けるなら1を返す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_native_wheel(x: f32, y: f32, delta_x: f32, delta_y: f32) -> u32 {
	let delta = Point {
		x: delta_x,
		y: delta_y,
	};

	with_app(false, |app| app.native_wheel(Point { x, y }, delta)).into()
}

/// キーが押された、または離された。処理したら1を返す。
///
/// # Safety
/// `key` と `code` は、それぞれの長さの `ruvo_alloc` が返し、まだ渡していない領域であること。
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_key(
	key: *mut u8,
	key_len: usize,
	code: *mut u8,
	code_len: usize,
	is_down: u32,
	is_repeat: u32,
	modifier_bits: u32,
) -> u32 {
	// SAFETY: 呼び出し条件と同じ。2つは別の領域になる。
	let (key, code) = unsafe {
		(
			ffi::take_string(key, key_len),
			ffi::take_string(code, code_len),
		)
	};
	let event = KeyEvent {
		down: is_down != 0,
		key,
		code,
		repeat: is_repeat != 0,
		modifiers: modifiers(modifier_bits),
	};

	with_app(false, |app| app.handle(Event::Key(event))).into()
}

/// 入力欄が編集された。位置は UTF-16 で数え、変換中でなければ後ろの2つは負になる。
///
/// # Safety
/// `text` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_edit(
	text: *mut u8,
	len: usize,
	selection_start: u32,
	selection_end: u32,
	is_backward: u32,
	composing_start: i32,
	composing_end: i32,
) {
	let composing = usize::try_from(composing_start)
		.ok()
		.zip(usize::try_from(composing_end).ok());
	let state = EditState {
		// SAFETY: 呼び出し条件と同じ。
		text: unsafe { ffi::take_string(text, len) },
		selection: selection_start as usize..selection_end as usize,
		is_backward: is_backward != 0,
		composing: composing.map(|(start, end)| start..end),
	};

	with_app(false, |app| app.edit(&state));
}

/// 入力欄の外で選んだ文字があれば1を返す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_has_selection() -> u32 {
	with_app(false, |app| u32::from(app.has_selected_text()))
}

/// 入力欄の外で選んだ文字をクリップボードへ書く。書いたら1を返す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_copy_selection() -> u32 {
	with_app(false, |app| u32::from(app.copy_selected_text()))
}

/// つまみで動かす端を決める。`is_end` が0なら先頭。
#[unsafe(no_mangle)]
extern "C" fn ruvo_hold_selection(is_end: u32) {
	let end = if is_end != 0 {
		SelectionEnd::End
	} else {
		SelectionEnd::Start
	};

	with_app(false, |app| app.hold_selection(end));
}

/// 決めた端を、画面の点に最も近い文字まで動かす。
#[unsafe(no_mangle)]
extern "C" fn ruvo_extend_selection(x: f32, y: f32) {
	with_app(false, |app| app.extend_selection(Point { x, y }));
}

/// 入力欄の外の文字をすべて選ぶ。選んだら1を返す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_select_all() -> u32 {
	with_app(false, |app| u32::from(app.select_all_text()))
}

/// 入力欄の編集を元に戻す。`is_redo` が0でなければやり直す。
#[unsafe(no_mangle)]
extern "C" fn ruvo_restore_edit(is_redo: u32) {
	with_app(false, |app| app.restore_edit(is_redo != 0));
}

/// 複数行の入力欄でキャレットを動かす。`to` は keyboard-input.js の並びの番号。
#[unsafe(no_mangle)]
extern "C" fn ruvo_move_caret(to: u32, extend: u32) {
	let to = match to {
		0 => Motion::Left,
		1 => Motion::Right,
		2 => Motion::WordLeft,
		3 => Motion::WordRight,
		4 => Motion::Start,
		5 => Motion::End,
		6 => Motion::Up,
		7 => Motion::Down,
		8 => Motion::TextStart,
		9 => Motion::TextEnd,
		_ => return,
	};

	with_app(false, |app| app.move_caret(to, extend != 0));
}

/// 複数行の入力欄でキャレットを数行まとめて動かす。`is_down` が0なら上へ動く。
#[unsafe(no_mangle)]
extern "C" fn ruvo_move_page(is_down: u32, lines: u32, extend: u32) {
	let to = if is_down != 0 {
		Motion::Down
	} else {
		Motion::Up
	};

	with_app(false, |app| {
		for _ in 0..lines {
			app.move_caret(to, extend != 0);
		}
	});
}

/// 入力欄がフォーカスを失った。
#[unsafe(no_mangle)]
extern "C" fn ruvo_edit_end() {
	with_app(false, App::finish_edit);
}

/// 画像の読み込みが終わった。失敗したら `error` に理由が入る。
///
/// # Safety
/// `error` は `ruvo_alloc(len)` が返し、まだ渡していない領域であること。
#[unsafe(no_mangle)]
unsafe extern "C" fn ruvo_image_loaded(
	id: f64,
	width: f32,
	height: f32,
	error: *mut u8,
	len: usize,
) {
	// SAFETY: 呼び出し条件と同じ。
	let error = unsafe { ffi::take_string(error, len) };
	let result = if error.is_empty() {
		Ok(Size { width, height })
	} else {
		Err(error)
	};
	let id = id as u64;

	with_app(false, |app| app.handle(Event::ImageLoaded { id, result }));
}
