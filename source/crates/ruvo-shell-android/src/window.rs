//! Android の描画面（Surface）に画素を表示する。
//!
//! 主な機能
//! - Java の Surface から得た ANativeWindow の保持と解放
//! - CPU で描いた画素の転送
//! - logcat への出力
//!
//! 使う関数は NDK の libandroid と liblog の公開 API で、API 26 以前からある。

use ruvo_platform::msg;
use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr::{NonNull, null_mut};

use jni::sys::{JNIEnv, jobject};
use ruvo_platform::{LogLevel, RenderError};
use ruvo_render_cpu::Frame;

use crate::services::Surface;

/// 不透明な RGBX の8ビット。Engine の画面は常に不透明なので、下の画面と混ぜない。
const FORMAT_RGBX_8888: i32 = 2;

/// 1画素のバイト数。
const PIXEL: usize = 4;

/// logcat の1行に入る長さ。約4 KB を超えた分は OS に捨てられる。
const LOG_LINE: usize = 1000;

/// 中身を触らない、NDK の描画面。
#[repr(C)]
struct NativeWindow {
	_private: [u8; 0],
}

/// NDK の ANativeWindow_Buffer。並びは android/native_window.h と同じ。
#[repr(C)]
struct NativeBuffer {
	width: i32,
	height: i32,
	/// 1行の画素数。幅より大きいことがある。
	stride: i32,
	format: i32,
	bits: *mut c_void,
	reserved: [u32; 6],
}

// SAFETY: NDK の型を使い、Surface の所有権とロックを Window 側で管理する。
#[link(name = "android")]
unsafe extern "C" {
	/// JNI の Surface から参照数を増やした描画面を取得する。
	fn ANativeWindow_fromSurface(env: *mut JNIEnv, surface: jobject) -> *mut NativeWindow;
	/// 取得した描画面への参照を一つ返す。
	fn ANativeWindow_release(window: *mut NativeWindow);
	/// 画素数とピクセル形式を設定する。
	fn ANativeWindow_setBuffersGeometry(
		window: *mut NativeWindow,
		width: i32,
		height: i32,
		format: i32,
	) -> i32;
	/// 描画中だけ有効なバッファを取得し、書き込みのためにロックする。
	fn ANativeWindow_lock(
		window: *mut NativeWindow,
		buffer: *mut NativeBuffer,
		dirty: *mut c_void,
	) -> i32;
	/// ロックを解放して書き込んだバッファを表示キューに渡す。
	fn ANativeWindow_unlockAndPost(window: *mut NativeWindow) -> i32;
}

// SAFETY: 呼び出し中は C 文字列を所有する側がバッファを保持する。
#[link(name = "log")]
unsafe extern "C" {
	/// 終端付きのタグと本文を Android のログに送る。
	fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// OS から借りている描画面。破棄すると返す。
pub struct Window {
	window: NonNull<NativeWindow>,
	/// 最後に設定した画素の大きさ。
	size: (u32, u32),
}

impl Window {
	/// Java の Surface から作る。既に使えない Surface なら `None`。
	///
	/// # Safety
	///
	/// `env` は今のスレッドの有効な JNI 環境で、`surface` は android.view.Surface への有効な
	/// 参照でなければならない。どちらも呼び出しの間だけ有効であればよい。
	pub unsafe fn from_surface(env: *mut JNIEnv, surface: jobject) -> Option<Self> {
		// SAFETY: 引数の条件は呼び出し側が保証する。戻り値は参照を1つ持ち、Drop で返す。
		let window = unsafe { ANativeWindow_fromSurface(env, surface) };

		Some(Self {
			window: NonNull::new(window)?,
			size: (0, 0),
		})
	}

	/// 描画面の画素の大きさを合わせる。表示の大きさと違えば、OS が拡大縮小する。
	fn set_size(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
		if self.size == (width, height) {
			return Ok(());
		}

		// SAFETY: window は Drop まで有効で、UI スレッドだけが使う。
		let status = unsafe {
			ANativeWindow_setBuffersGeometry(
				self.window.as_ptr(),
				width as i32,
				height as i32,
				FORMAT_RGBX_8888,
			)
		};

		if status != 0 {
			return Err(RenderError(msg!("screen.resize", status)));
		}

		self.size = (width, height);
		Ok(())
	}
}

impl Surface for Window {
	/// 画素を写して表示する。
	fn present(&mut self, frame: Frame<'_>) -> Result<(), RenderError> {
		self.set_size(frame.width, frame.height)?;
		let mut buffer = NativeBuffer {
			width: 0,
			height: 0,
			stride: 0,
			format: 0,
			bits: null_mut(),
			reserved: [0; 6],
		};
		// SAFETY: window は有効で、buffer は NDK と同じ並びの書き込める領域である。
		// dirty が null なら、全体を書き換えることを表す。
		let status =
			unsafe { ANativeWindow_lock(self.window.as_ptr(), &raw mut buffer, null_mut()) };

		if status != 0 {
			return Err(RenderError(msg!("screen.surface", status)));
		}

		copy(&buffer, frame);
		// SAFETY: 直前の lock が成功している。この後 buffer の画素には触れない。
		let status = unsafe { ANativeWindow_unlockAndPost(self.window.as_ptr()) };

		if status != 0 {
			return Err(RenderError(msg!("screen.post", status)));
		}

		Ok(())
	}
}

/// 画素を1行ずつ写す。大きさが違えば、重なる部分だけを写す。
fn copy(buffer: &NativeBuffer, frame: Frame<'_>) {
	let size = |value: i32| usize::try_from(value).unwrap_or(0);

	// 大きさの変更が間に合わず、違う形式の領域が返ることに備える。
	if buffer.bits.is_null() || buffer.format != FORMAT_RGBX_8888 {
		return;
	}

	let source_row = frame.width as usize * PIXEL;
	let row = size(buffer.width.min(buffer.stride)) * PIXEL;
	let row = row.min(source_row);

	if row == 0 {
		return;
	}

	let rows = frame.pixels.chunks_exact(source_row);

	for (y, source) in rows.take(size(buffer.height)).enumerate() {
		// SAFETY: lock した領域は stride * height * 4 バイトあり、unlock まで他から使われない。
		// y は height 未満、row は stride * 4 以下なので、書き込みは領域に収まる。
		// source は row 以上の長さがあり、別に確保した領域なので重ならない。
		unsafe {
			let target = buffer
				.bits
				.cast::<u8>()
				.add(y * size(buffer.stride) * PIXEL);

			target.copy_from_nonoverlapping(source.as_ptr(), row);
		}
	}
}

impl Drop for Window {
	/// 描画面を OS に返す。
	fn drop(&mut self) {
		// SAFETY: from_surface で得た参照を、1回だけ返す。
		unsafe { ANativeWindow_release(self.window.as_ptr()) };
	}
}

/// logcat に、`Ruvo` のタグで出す。
pub fn log(level: LogLevel, message: &str) {
	let priority = match level {
		LogLevel::Debug => 3,
		LogLevel::Info => 4,
		LogLevel::Warn => 5,
		LogLevel::Error => 6,
	};

	for line in message.lines() {
		let characters: Vec<char> = line.chars().collect();

		for part in characters.chunks(LOG_LINE) {
			let text: String = part.iter().filter(|c| **c != '\0').collect();
			let Ok(text) = CString::new(text) else {
				continue;
			};

			// SAFETY: どちらも終端のある文字列で、呼び出しの間だけ読まれる。
			unsafe { __android_log_write(priority, c"Ruvo".as_ptr(), text.as_ptr()) };
		}
	}
}
