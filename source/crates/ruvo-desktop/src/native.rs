//! アプリの C++ のコードと、バックグラウンド処理の呼び出しを、画面のスレッドの外で動かす。
//!
//! 主な機能
//! - 実行ファイルの隣にある、CLI が作った共有ライブラリを開く
//! - 結果と、続けて届く値をためて、画面のスレッドを起こす
//!
//! 結果はどのスレッドからも届く。C の関数には受け取り手を渡せないので、プロセスに一つだけの
//! 待ち行列を使う。引数と戻り値は記録しない。

use ruvo_platform::msg;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{Mutex, MutexGuard, OnceLock};

use ruvo_platform::{DeviceError, NativeCall, ServiceReply};

use crate::{background, system};

/// C++ が結果を返す関数。status が 0 なら data は JSON、それ以外は失敗の種類。
type Done = extern "C" fn(id: u64, status: c_int, data: *const c_char);
/// C++ が続けて届く値を渡す関数。
type Event = extern "C" fn(module: *const c_char, name: *const c_char, data: *const c_char);
type Modules = unsafe extern "C" fn() -> *const c_char;
type Start = unsafe extern "C" fn(u64, *const c_char, *const c_char, *const c_char, Done);
type Listen = unsafe extern "C" fn(Event);
type ViewCreate = unsafe extern "C" fn(*const c_char, *mut c_void) -> *mut c_void;
type ViewUpdate = unsafe extern "C" fn(*mut c_void, *const c_char);
type ViewPlace = unsafe extern "C" fn(*mut c_void, *const c_int, *const c_int, c_int);
type ViewRelease = unsafe extern "C" fn(*mut c_void);

/// アプリの機能の名前の始まり。CLI が付ける。
const PREFIX: &str = "app_";

/// 画面のスレッドに渡すもの。
pub(crate) enum Outcome {
	Reply(u64, Result<ServiceReply, DeviceError>),
	#[cfg(feature = "notifications")]
	Notification(u64, Result<ruvo_platform::NotificationOutcome, DeviceError>),
	Event {
		module: String,
		name: String,
		data: String,
	},
}

/// 画面のスレッドを起こす関数。
type Wake = Box<dyn Fn() + Send>;

/// まだ画面のスレッドが受け取っていないもの。
struct Queue {
	waiting: Vec<Outcome>,
	wake: Option<Wake>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
	waiting: Vec::new(),
	wake: None,
});
static LOADED: OnceLock<Option<Library>> = OnceLock::new();
static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();

/// 途中で失敗したスレッドがあっても、残りの結果は受け取れるようにする。
fn queue() -> MutexGuard<'static, Queue> {
	QUEUE.lock().unwrap_or_else(|error| error.into_inner())
}

/// 画面のスレッドに渡すものを加える。どのスレッドからも呼べる。
pub(crate) fn deliver(outcome: Outcome) {
	let mut queue = queue();

	queue.waiting.push(outcome);

	// 二つ目からは、最初の知らせでまとめて受け取る。
	if queue.waiting.len() == 1
		&& let Some(wake) = &queue.wake
	{
		wake();
	}
}

/// 画面のスレッドを起こす方法を決める。先に届いていたものがあれば、すぐに起こす。
pub fn set_wake(wake: impl Fn() + Send + 'static) {
	let mut queue = queue();

	if !queue.waiting.is_empty() {
		wake();
	}

	queue.wake = Some(Box::new(wake));
}

/// 届いたものをすべて受け取る。
pub(crate) fn take() -> Vec<Outcome> {
	std::mem::take(&mut queue().waiting)
}

/// 開いた共有ライブラリの関数。
struct Library {
	modules: Modules,
	start: Start,
	/// Windows の UI 部品の操作。ほかの OS にはない。
	views: Option<Views>,
}

#[derive(Clone, Copy)]
struct Views {
	create: ViewCreate,
	update: ViewUpdate,
	place: ViewPlace,
	release: ViewRelease,
}

/// 共有ライブラリを一度だけ開く。C++ のコードがないアプリでは None。
fn library() -> Option<&'static Library> {
	LOADED.get_or_init(load).as_ref()
}

/// 実行ファイルの隣だけを探す。検索パスにある別のライブラリは開かない。
fn load() -> Option<Library> {
	let path = std::env::current_exe()
		.ok()?
		.with_file_name(ruvo_protocol::NATIVE_LIBRARY);

	if !path.is_file() {
		return None;
	}

	// SAFETY: アプリと一緒に CLI が作ったライブラリで、初期化の処理はアプリ自身のコードである。
	let library = match unsafe { libloading::Library::new(&path) } {
		Ok(library) => library,
		Err(error) => {
			eprintln!("[error] {}", msg!("native.load", error));
			return None;
		}
	};

	// SAFETY: cpp/bridge.cpp が、各名前で同じ引数の C の関数を公開している。
	let found = unsafe {
		let modules = library.get::<Modules>(b"ruvo_native_modules\0").ok()?;
		let start = library.get::<Start>(b"ruvo_native_start\0").ok()?;
		let listen = library.get::<Listen>(b"ruvo_native_listen\0").ok()?;

		// event は 'static な関数で、C++ は保持して任意のスレッドから呼ぶ。
		listen(event);
		let views = || -> Option<Views> {
			Some(Views {
				create: *library.get::<ViewCreate>(b"ruvo_view_create\0").ok()?,
				update: *library.get::<ViewUpdate>(b"ruvo_view_update\0").ok()?,
				place: *library.get::<ViewPlace>(b"ruvo_view_place\0").ok()?,
				release: *library.get::<ViewRelease>(b"ruvo_view_release\0").ok()?,
			})
		};

		Library {
			modules: *modules,
			start: *start,
			views: views(),
		}
	};

	// 動いているスレッドと関数を残すため、終了まで閉じない。
	std::mem::forget(library);
	Some(found)
}

/// 画面に重ねる、アプリの UI 部品一つ。作ったスレッドだけで使う。
pub struct ViewHandle {
	handle: std::ptr::NonNull<c_void>,
	views: Views,
}

impl ViewHandle {
	/// `parent` の子のウィンドウに部品の場所を作る。組み込んでいなければ None。
	///
	/// `parent` は、このスレッドが持つ有効なウィンドウの番号であること。
	pub fn create(module: &str, parent: isize) -> Option<Self> {
		let views = library()?.views?;
		let module = CString::new(module).ok()?;
		// SAFETY: 文字列は呼び出しの間だけ有効で、呼び出し元が有効なウィンドウを渡す。
		let handle = unsafe { (views.create)(module.as_ptr(), parent as *mut c_void) };

		// SAFETY: 同じライブラリの生成結果と操作関数を渡す。ライブラリは閉じない。
		unsafe { Self::from_raw(handle, views) }
	}

	/// 生成に成功したときだけ解放の責任を引き取る。
	///
	/// # Safety
	/// handle は null か、views で生成し、このスレッドで一度だけ返す未解放の部品であること。
	unsafe fn from_raw(handle: *mut c_void, views: Views) -> Option<Self> {
		Some(Self {
			handle: std::ptr::NonNull::new(handle)?,
			views,
		})
	}

	/// 属性の JSON を渡す。
	pub fn update(&self, data: &str) {
		if let Ok(data) = CString::new(data) {
			// SAFETY: handle は解放するまで有効で、文字列は呼び出しの間だけ使う。
			unsafe { (self.views.update)(self.handle.as_ptr(), data.as_ptr()) };
		}
	}

	/// 切り抜きと部品の位置を画素で決める。`[x, y, 幅, 高さ]` で、部品は切り抜きの左上が原点。
	pub fn place(&self, clip: [i32; 4], inner: [i32; 4], visible: bool) {
		// SAFETY: どちらも 4 要素の配列で、呼び出しの間だけ読まれる。
		unsafe {
			(self.views.place)(
				self.handle.as_ptr(),
				clip.as_ptr(),
				inner.as_ptr(),
				c_int::from(visible),
			)
		};
	}
}

impl Drop for ViewHandle {
	/// 作ったスレッドで、一度だけ解放する。
	fn drop(&mut self) {
		// SAFETY: handle は create で受け取り、まだ解放していない。
		unsafe { (self.views.release)(self.handle.as_ptr()) };
	}
}

/// 使える機能の名前。`own` はホストの OS だけの機能。
pub(crate) fn modules(own: &[&'static str]) -> &'static [&'static str] {
	NAMES.get_or_init(|| {
		let mut names = own.to_vec();

		names.push(background::MODULE);
		names.push(system::MODULE);

		#[cfg(feature = "photos")]
		names.push(crate::photos::MODULE);

		if let Some(library) = library() {
			// SAFETY: C++ は解放しない、NUL で終わる文字列を返す。
			let listed = unsafe { CStr::from_ptr((library.modules)()) };
			let listed: Vec<String> = serde_json::from_slice(listed.to_bytes()).unwrap_or_default();

			// 名前は起動中に一度だけ確保し、終了まで解放しない。
			names.extend(
				listed
					.into_iter()
					.filter(|name| name.starts_with(PREFIX))
					.map(|name| &*Box::leak(name.into_boxed_str())),
			);
		}

		names
	})
}

/// 画面のスレッドの外で処理する機能か。違うものはホストが処理する。
pub(crate) fn owns(call: &NativeCall) -> bool {
	#[cfg(feature = "photos")]
	if call.module == crate::photos::MODULE {
		return true;
	}

	call.module == background::MODULE
		|| call.module == system::MODULE
		|| call.module.starts_with(PREFIX)
}

/// 呼び出しを始める。結果は必ず [`take`] で受け取る。
pub(crate) fn start(token: u64, call: NativeCall) {
	if call.module == background::MODULE {
		background::start(token, call);
		return;
	}

	if call.module == system::MODULE {
		system::start(token, call);
		return;
	}

	#[cfg(feature = "photos")]
	if call.module == crate::photos::MODULE {
		crate::photos::start(token, call);
		return;
	}

	if let Err(error) = start_code(token, call) {
		deliver(Outcome::Reply(token, Err(error)));
	}
}

/// C++ の関数に渡す。
fn start_code(token: u64, call: NativeCall) -> Result<(), DeviceError> {
	let library = library().ok_or(DeviceError::Unavailable)?;
	let text = |value: String| CString::new(value).map_err(|_| DeviceError::Invalid);
	let (module, method, args) = (text(call.module)?, text(call.method)?, text(call.args)?);

	// SAFETY: 文字列は呼び出しの間だけ有効で、C++ は戻る前に複製する。done は 'static な関数である。
	unsafe { (library.start)(token, module.as_ptr(), method.as_ptr(), args.as_ptr(), done) };
	Ok(())
}

/// C++ の失敗の番号を、共通の失敗に変える。
fn failure(status: c_int) -> DeviceError {
	match status {
		1 => DeviceError::Unavailable,
		3 => DeviceError::Invalid,
		_ => DeviceError::Io,
	}
}

/// NUL で終わる文字列を複製する。null か、UTF-8 でなければ None。
///
/// # Safety
///
/// `text` は null か、呼び出しの間有効な NUL 終端の文字列であること。
unsafe fn copy(text: *const c_char) -> Option<String> {
	if text.is_null() {
		return None;
	}

	// SAFETY: 呼び出し元が条件を満たす。
	unsafe { CStr::from_ptr(text) }
		.to_str()
		.ok()
		.map(str::to_owned)
}

/// C++ のスレッドから呼ばれ、結果を加える。
extern "C" fn done(id: u64, status: c_int, data: *const c_char) {
	let result = if status == 0 {
		// SAFETY: C++ は呼び出しの間だけ有効な文字列を渡す。
		unsafe { copy(data) }
			.map(ServiceReply::Json)
			.ok_or(DeviceError::Corrupt)
	} else {
		Err(failure(status))
	};

	deliver(Outcome::Reply(id, result));
}

/// C++ の任意のスレッドから呼ばれ、続けて届く値を加える。
extern "C" fn event(module: *const c_char, name: *const c_char, data: *const c_char) {
	// SAFETY: C++ は呼び出しの間だけ有効な文字列を渡す。
	let (module, name, data) = unsafe { (copy(module), copy(name), copy(data)) };

	if let (Some(module), Some(name), Some(data)) = (module, name, data) {
		deliver(Outcome::Event { module, name, data });
	}
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::atomic::{AtomicUsize, Ordering};

	use super::*;

	/// 生成に失敗した部品を解放せず、生成した部品を一度だけ返す。
	#[test]
	fn only_created_views_are_released() {
		static RELEASES: AtomicUsize = AtomicUsize::new(0);

		/// 生成はテストで代行する。
		extern "C" fn create(_: *const c_char, _: *mut c_void) -> *mut c_void {
			std::ptr::null_mut()
		}

		/// テストでは属性を変更しない。
		extern "C" fn update(_: *mut c_void, _: *const c_char) {}

		/// テストでは表示しない。
		extern "C" fn place(_: *mut c_void, _: *const c_int, _: *const c_int, _: c_int) {}

		/// C++ の代わりに、解放の呼び出し回数だけを数える。
		extern "C" fn release(_: *mut c_void) {
			RELEASES.fetch_add(1, Ordering::Relaxed);
		}

		let views = Views {
			create,
			update,
			place,
			release,
		};
		let mut view = 0_u8;

		// SAFETY: 代役は値を参照せず、view の生存中に所有者を破棄する。
		unsafe {
			assert!(ViewHandle::from_raw(std::ptr::null_mut(), views).is_none());
			assert_eq!(RELEASES.load(Ordering::Relaxed), 0);
			drop(ViewHandle::from_raw((&raw mut view).cast(), views).unwrap());
		}
		assert_eq!(RELEASES.load(Ordering::Relaxed), 1);
	}

	/// テスト用の JSON の応答かどうか。
	fn is_json(outcome: &Outcome, id: u64, expected: &str) -> bool {
		matches!(outcome, Outcome::Reply(token, Ok(ServiceReply::Json(text)))
			if *token == id && text == expected)
	}

	/// 失敗の応答かどうか。
	fn is_error(outcome: &Outcome, id: u64, expected: DeviceError) -> bool {
		matches!(outcome, Outcome::Reply(token, Err(error)) if *token == id && *error == expected)
	}

	/// C++ と同じ呼び方で、別のスレッドからの結果、不正な文字列、起こし方の差し替えを確かめる。
	///
	/// 待ち行列はプロセスに一つなので、順番の要る確認を一つのテストにまとめる。
	#[test]
	fn callbacks_copy_values_and_survive_replacement() {
		let wakes = Arc::new(AtomicUsize::new(0));
		let old = Arc::new(());
		let held = Arc::clone(&old);

		// 画面ができる前に届いた結果も、待ち行列に残る。
		std::thread::spawn(|| {
			let text = CString::new("[1]").unwrap();

			done(1, 0, text.as_ptr());
			// 呼び出しから戻った後に、C++ は文字列を解放する。複製していなければ壊れる。
			drop(text);
		})
		.join()
		.unwrap();

		set_wake(move || {
			let _ = &held;
		});
		let count = Arc::clone(&wakes);

		set_wake(move || {
			count.fetch_add(1, Ordering::SeqCst);
		});
		assert_eq!(Arc::strong_count(&old), 1, "前の起こし方が残っています");
		assert_eq!(wakes.load(Ordering::SeqCst), 1);

		let found = take();

		assert_eq!(found.len(), 1);
		assert!(is_json(&found[0], 1, "[1]"));

		// null と UTF-8 でない文字列は、読まずに失敗にする。
		let broken = CString::new([0xff]).unwrap();
		let name = CString::new("app_sample").unwrap();

		done(2, 0, std::ptr::null());
		done(3, 0, broken.as_ptr());
		done(4, 1, std::ptr::null());
		event(name.as_ptr(), std::ptr::null(), name.as_ptr());
		event(name.as_ptr(), name.as_ptr(), broken.as_ptr());
		event(name.as_ptr(), name.as_ptr(), name.as_ptr());
		// まとめて受け取るので、起こすのは最初の一回だけ。
		assert_eq!(wakes.load(Ordering::SeqCst), 2);

		let found = take();

		assert_eq!(found.len(), 4);
		assert!(is_error(&found[0], 2, DeviceError::Corrupt));
		assert!(is_error(&found[1], 3, DeviceError::Corrupt));
		assert!(is_error(&found[2], 4, DeviceError::Unavailable));
		assert!(matches!(&found[3], Outcome::Event { module, .. } if module == "app_sample"));

		// 同時に届いても、失わず、二重にもならない。
		let threads: Vec<_> = (0..8)
			.map(|index| {
				std::thread::spawn(move || {
					for id in 0..50 {
						let text = CString::new(id.to_string()).unwrap();

						done(100 + index * 50 + id, 0, text.as_ptr());
					}
				})
			})
			.collect();

		for thread in threads {
			thread.join().unwrap();
		}

		let mut ids: Vec<u64> = take()
			.iter()
			.filter_map(|outcome| match outcome {
				Outcome::Reply(id, Ok(_)) => Some(*id),
				_ => None,
			})
			.collect();

		ids.sort_unstable();
		assert_eq!(ids, (100..500).collect::<Vec<_>>());
		assert!(take().is_empty());
	}
}
