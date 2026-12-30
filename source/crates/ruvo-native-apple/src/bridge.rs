//! Swift のライブラリとの C の受け口。
//!
//! Swift は任意のスレッドで結果を返す。ここでメインキューに移し、Engine の処理中には
//! 届かないようにする。引数、結果、端末トークンの中身はログに出さない。

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_foundation::NSBundle;
use ruvo_platform::{DeviceError, NativeCall, ServiceReply};

/// OS のエラー文は渡さず、固定の種類だけを返す。
pub type Reply = Result<ServiceReply, DeviceError>;

/// 参照する記号を、開いた時点ですべて解決する。
const RTLD_NOW: c_int = 2;
/// CLI がアプリの Frameworks に置くライブラリの名前。
const LIBRARY: &str = "libRuvoNative.dylib";
/// 実機向けの配布版では、framework に入る。
const FRAMEWORK: &str = "RuvoNative.framework/RuvoNative";

/// Swift が結果を返す関数。status が 0 なら data は JSON、それ以外は失敗の種類。
type Done = extern "C" fn(id: u64, status: c_int, data: *const c_char);
/// Swift が続けて届く値を渡す関数。
type Event = extern "C" fn(module: *const c_char, name: *const c_char, data: *const c_char);

/// Swift のライブラリが公開する関数。
struct Library {
	modules: unsafe extern "C" fn() -> *const c_char,
	start: unsafe extern "C" fn(u64, *const c_char, *const c_char, *const c_char, Done),
	cancel: unsafe extern "C" fn(u64),
	listen: unsafe extern "C" fn(Event),
	launch: unsafe extern "C" fn(),
	push_token: unsafe extern "C" fn(*const u8, usize, c_int),
	view_create: unsafe extern "C" fn(*const c_char) -> *mut c_void,
	view_update: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
	view_release: unsafe extern "C" fn(*mut c_void),
}

// SAFETY: 関数の指す先は読み取り専用のコードで、どのスレッドから呼んでもよい。
unsafe impl Send for Library {}
// SAFETY: 同上。値を書き換えない。
unsafe impl Sync for Library {}

// SAFETY: どちらも dlfcn.h の宣言と同じ形。
unsafe extern "C" {
	fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
	fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// 結果を待っている依頼。
struct Waiting {
	/// Engine が付けた番号。
	token: u64,
	send: Box<dyn FnOnce(Reply)>,
}

/// 続けて届く値の渡し先。
type Sink = Rc<dyn Fn(&str, &str, &str)>;

thread_local! {
	/// アプリの終了まで重ならない番号で依頼を見分ける。メインスレッドだけで使う。
	static WAITING: RefCell<BTreeMap<u64, Waiting>> = const { RefCell::new(BTreeMap::new()) };
	static LAST: Cell<u64> = const { Cell::new(0) };
	static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

static LOADED: OnceLock<Option<Library>> = OnceLock::new();
static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();

/// アプリに入っているライブラリを一度だけ開く。ないアプリでは None。
fn library() -> Option<&'static Library> {
	LOADED.get_or_init(load).as_ref()
}

/// ライブラリを開き、関数をすべて取り出す。一つでも欠ければ使わない。
// 型は Library の各欄が決める。
#[allow(clippy::missing_transmute_annotations)]
fn load() -> Option<Library> {
	let folder = PathBuf::from(NSBundle::mainBundle().privateFrameworksPath()?.to_string());
	let framework = folder.join(FRAMEWORK);
	let file = if framework.is_file() {
		framework
	} else {
		folder.join(LIBRARY)
	};
	let path = CString::new(file.as_os_str().as_bytes()).ok()?;
	// SAFETY: 署名したアプリの中の、CLI が作ったライブラリだけを開く。文字列は NUL で終わる。
	let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };

	if handle.is_null() {
		return None;
	}

	let find = |name: &CStr| {
		// SAFETY: handle は開けたことを確かめたもので、閉じない。
		let found = unsafe { dlsym(handle, name.as_ptr()) };

		(!found.is_null()).then_some(found)
	};

	// SAFETY: swift/Bridge.swift が、各名前で同じ引数の C の関数を公開している。
	unsafe {
		Some(Library {
			modules: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_native_modules")?),
			start: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_native_start")?),
			cancel: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_native_cancel")?),
			listen: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_native_listen")?),
			launch: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_native_launch")?),
			push_token: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_native_push_token")?),
			view_create: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_view_create")?),
			view_update: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_view_update")?),
			view_release: std::mem::transmute::<*mut c_void, _>(find(c"ruvo_view_release")?),
		})
	}
}

/// アプリに組み込まれた機能の名前。SDK の hostInfo.native に渡す。
pub fn modules() -> &'static [&'static str] {
	NAMES.get_or_init(|| {
		let Some(library) = library() else {
			return Vec::new();
		};
		// SAFETY: Swift は解放しない静的な C の文字列を返す。
		let listed = unsafe { CStr::from_ptr((library.modules)()) };
		let listed: Vec<String> = serde_json::from_slice(listed.to_bytes()).unwrap_or_default();

		let known = |name: &str| crate::MODULES.into_iter().find(|item| *item == name);

		listed
			.into_iter()
			.filter_map(|name| {
				if let Some(name) = known(&name) {
					return Some(name);
				}

				// アプリ自身の機能の名前は、起動中に一度だけ確保し、終了まで解放しない。
				name.starts_with(crate::APP_PREFIX)
					.then(|| &*Box::leak(name.into_boxed_str()))
			})
			.collect()
	})
}

/// 画面に重ねる、アプリの UI 部品一つ。メインスレッドだけで使う。
pub struct ViewHandle {
	handle: std::ptr::NonNull<c_void>,
	release: unsafe extern "C" fn(*mut c_void),
}

impl ViewHandle {
	/// `module` の部品を作る。組み込んでいなければ None。
	pub fn create(module: &str) -> Option<Self> {
		MainThreadMarker::new()?;

		let library = library()?;
		let module = CString::new(module).ok()?;
		// SAFETY: メインスレッドで呼び、文字列は呼び出しの間だけ有効である。
		let handle = unsafe { (library.view_create)(module.as_ptr()) };

		// SAFETY: 同じライブラリの生成結果と解放関数を渡す。ライブラリは閉じない。
		unsafe { Self::from_raw(handle, library.view_release) }
	}

	/// 生成に成功したときだけ解放の責任を引き取る。
	///
	/// # Safety
	/// handle は null か、このスレッドで release に一度だけ返す未解放の部品であること。
	unsafe fn from_raw(
		handle: *mut c_void,
		release: unsafe extern "C" fn(*mut c_void),
	) -> Option<Self> {
		Some(Self {
			handle: std::ptr::NonNull::new(handle)?,
			release,
		})
	}

	/// 値を渡し、表示する UIView か NSView を返す。表示は部品が持ち続ける。
	pub fn update(&self, data: &str) -> Option<*mut c_void> {
		let library = library()?;
		let data = CString::new(data).ok()?;
		// SAFETY: handle は解放するまで有効で、メインスレッドから呼ぶ。
		let view = unsafe { (library.view_update)(self.handle.as_ptr(), data.as_ptr()) };

		(!view.is_null()).then_some(view)
	}
}

impl Drop for ViewHandle {
	/// 作ったときと同じスレッドで、一度だけ解放する。
	fn drop(&mut self) {
		// SAFETY: 生成に成功した部品を、作ったメインスレッドで同じライブラリに返す。
		unsafe { (self.release)(self.handle.as_ptr()) };
	}
}

/// 起動の途中で呼ぶ。バックグラウンド処理は、起動が終わる前に登録しなければならない。
pub fn launch() {
	if let Some(library) = library() {
		// SAFETY: 引数のない関数で、メインスレッドから呼ぶ。
		unsafe { (library.launch)() };
	}
}

/// APNs が返した端末トークンを渡す。失敗なら None。
pub fn push_token(token: Option<&[u8]>) {
	let Some(library) = library() else {
		return;
	};

	match token {
		// SAFETY: 長さと合う読み取り専用の領域を、呼び出しの間だけ渡す。
		Some(bytes) => unsafe { (library.push_token)(bytes.as_ptr(), bytes.len(), 0) },
		// SAFETY: 失敗では領域を読まない。
		None => unsafe { (library.push_token)(std::ptr::null(), 0, 1) },
	}
}

/// 続けて届く値の渡し先を決める。画面を作るたびに置き換える。
pub fn listen(sink: impl Fn(&str, &str, &str) + 'static) {
	let Some(library) = library() else {
		return;
	};

	SINK.with_borrow_mut(|current| *current = Some(Rc::new(sink)));
	// SAFETY: event は 'static な関数で、Swift は保持して任意のスレッドから呼ぶ。
	unsafe { (library.listen)(event) };
}

/// 依頼を始める。結果は、この関数から戻った後にメインスレッドで `finish` に渡す。
pub fn start(
	token: u64,
	call: NativeCall,
	finish: impl FnOnce(Reply) + 'static,
) -> Result<(), DeviceError> {
	MainThreadMarker::new().ok_or(DeviceError::Unavailable)?;

	let library = library().ok_or(DeviceError::Unavailable)?;
	let text = |value: String| CString::new(value).map_err(|_| DeviceError::Invalid);
	let (module, method, args) = (text(call.module)?, text(call.method)?, text(call.args)?);
	let id = LAST.get() + 1;

	LAST.set(id);
	// 結果は必ずメインキューを経由するので、登録より先に届くことはない。
	WAITING.with_borrow_mut(|waiting| {
		waiting.insert(
			id,
			Waiting {
				token,
				send: Box::new(finish),
			},
		)
	});
	// SAFETY: 文字列は呼び出しの間だけ有効で、Swift は戻る前に複製する。
	unsafe { (library.start)(id, module.as_ptr(), method.as_ptr(), args.as_ptr(), done) };
	Ok(())
}

/// 番号の合う依頼を取り消す。OS が確定した購入や保存は戻らないことがある。
pub fn cancel(token: u64) {
	let stopped = WAITING.with_borrow_mut(|waiting| {
		let id = waiting
			.iter()
			.find_map(|(id, item)| (item.token == token).then_some(*id))?;

		waiting.remove(&id).map(|_| id)
	});

	if let (Some(id), Some(library)) = (stopped, library()) {
		// SAFETY: 数値だけを渡す。
		unsafe { (library.cancel)(id) };
	}
}

/// Swift が返した状態の番号を、共通の失敗に変える。
fn error(status: c_int) -> DeviceError {
	match status {
		1 => DeviceError::Unavailable,
		2 => DeviceError::Denied,
		3 => DeviceError::Invalid,
		4 => DeviceError::TooLarge,
		5 => DeviceError::Timeout,
		6 => DeviceError::Busy,
		7 => DeviceError::Cancelled,
		9 => DeviceError::Exists,
		10 => DeviceError::Corrupt,
		_ => DeviceError::Io,
	}
}

/// NUL で終わる文字列を複製する。読めなければ None。
///
/// # Safety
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

/// Swift から任意のスレッドで呼ばれ、結果をメインキューに移す。
extern "C" fn done(id: u64, status: c_int, data: *const c_char) {
	// SAFETY: Swift は呼び出しの間だけ有効な文字列か null を渡す。
	let text = unsafe { copy(data) };
	let reply = match (status, text) {
		(0, Some(text)) => Ok(ServiceReply::Json(text)),
		(0, None) => Ok(ServiceReply::Json("null".to_owned())),
		(status, _) => Err(error(status)),
	};

	DispatchQueue::main().exec_async(move || {
		// 取り出してから呼び、呼び出し先が次の依頼を始められるようにする。
		let item = WAITING.with_borrow_mut(|waiting| waiting.remove(&id));

		if let Some(item) = item {
			(item.send)(reply);
		}
	});
}

/// Swift から任意のスレッドで呼ばれ、続けて届く値をメインキューに移す。
extern "C" fn event(module: *const c_char, name: *const c_char, data: *const c_char) {
	// SAFETY: Swift は呼び出しの間だけ有効な文字列を渡す。
	let (Some(module), Some(name), Some(data)) =
		(unsafe { copy(module) }, unsafe { copy(name) }, unsafe {
			copy(data)
		})
	else {
		return;
	};

	DispatchQueue::main().exec_async(move || {
		// 複製してから呼び、渡し先の中で置き換えても借用が重ならないようにする。
		let sink = SINK.with_borrow(Clone::clone);

		if let Some(sink) = sink {
			sink(&module, &name, &data);
		}
	});
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::sync::atomic::{AtomicUsize, Ordering};

	static RELEASES: AtomicUsize = AtomicUsize::new(0);

	/// Swift の代わりに、解放の呼び出し回数だけを数える。
	extern "C" fn release(_: *mut c_void) {
		RELEASES.fetch_add(1, Ordering::Relaxed);
	}

	/// 生成に失敗した部品を解放せず、生成した部品を一度だけ返す。
	#[test]
	fn only_created_views_are_released() {
		let mut view = 0_u8;
		// SAFETY: 代役は値を参照せず、view の生存中に所有者を破棄する。
		unsafe {
			assert!(ViewHandle::from_raw(std::ptr::null_mut(), release).is_none());
			assert_eq!(RELEASES.load(Ordering::Relaxed), 0);
			drop(ViewHandle::from_raw((&raw mut view).cast(), release).unwrap());
		}
		assert_eq!(RELEASES.load(Ordering::Relaxed), 1);
	}
}
