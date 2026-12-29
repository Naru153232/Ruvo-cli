//! Media Foundation の読み込みと、再生の通知の受け取り。
//!
//! 主な機能
//! - Media Foundation のない Windows でも起動できるよう、実行時に DLL を読み込む
//! - 作業スレッドに届く通知をためて、画面のスレッドを起こす

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::Media::MediaFoundation::{
	CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFByteStream, IMFMediaEngineClassFactory,
	IMFMediaEngineNotify, IMFMediaEngineNotify_Vtbl, MF_VERSION, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IAgileObject, IStream};
use windows::Win32::System::LibraryLoader::{
	GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Result, s, w};

/// 再生の通知がたまったことを知らせるメッセージ。
pub const WM_MEDIA: u32 = WM_APP + 5;

/// `GetProcAddress` が返す、型の決まっていない関数。
type Function = unsafe extern "system" fn() -> isize;
type StartUp = unsafe extern "system" fn(u32, u32) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type CreateByteStream = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;

/// 使えるようにした Media Foundation。プロセスの終了まで手放さない。
pub struct Library {
	create_attributes: CreateAttributes,
	create_byte_stream: CreateByteStream,
	pub factory: IMFMediaEngineClassFactory,
}

impl Library {
	/// 読み込んで始める。Media Foundation を含まない Windows N などでは `None`。
	pub fn load() -> Option<Self> {
		// SAFETY: OS のフォルダーにある DLL だけを読み、解放しないので、関数は終了まで有効である。
		// 型は mfapi.h の宣言と同じにする。COM はメインスレッドで初期化済みである。
		unsafe {
			let library =
				LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
			let start_up = GetProcAddress(library, s!("MFStartup"))?;
			let start_up = std::mem::transmute::<Function, StartUp>(start_up);
			let create_attributes = GetProcAddress(library, s!("MFCreateAttributes"))?;
			let create_attributes =
				std::mem::transmute::<Function, CreateAttributes>(create_attributes);
			let create_byte_stream = GetProcAddress(library, s!("MFCreateMFByteStreamOnStream"))?;
			let create_byte_stream =
				std::mem::transmute::<Function, CreateByteStream>(create_byte_stream);

			start_up(MF_VERSION, MFSTARTUP_FULL).ok().ok()?;

			Some(Self {
				create_attributes,
				create_byte_stream,
				factory: CoCreateInstance(
					&CLSID_MFMediaEngineClassFactory,
					None,
					CLSCTX_INPROC_SERVER,
				)
				.ok()?,
			})
		}
	}

	/// 空の設定を作る。
	pub fn attributes(&self) -> Result<IMFAttributes> {
		let mut created = std::ptr::null_mut();

		// SAFETY: 書き込み先は有効で、成功したときに受け取る参照を一つだけ所有する。
		unsafe {
			(self.create_attributes)(&mut created, 4).ok()?;
			Ok(IMFAttributes::from_raw(created))
		}
	}

	/// メモリの中身を、再生が読む形にする。
	pub fn byte_stream(&self, stream: &IStream) -> Result<IMFByteStream> {
		let mut created = std::ptr::null_mut();

		// SAFETY: stream は呼び出しの間有効で、必要な参照は作られた側が増やす。成功したときに
		// 受け取る参照を一つだけ所有する。
		unsafe {
			(self.create_byte_stream)(stream.as_raw(), &mut created).ok()?;
			Ok(IMFByteStream::from_raw(created))
		}
	}
}

/// 作業スレッドから届いた通知。
pub struct Notice {
	pub id: u64,
	/// `MF_MEDIA_ENGINE_EVENT` の番号。
	pub event: u32,
	/// 失敗の通知では `MF_MEDIA_ENGINE_ERR` の番号。
	pub detail: usize,
}

/// まだ処理していない通知。すべての再生で共有する。
#[derive(Clone, Default)]
pub struct Notices(Arc<Mutex<Vec<Notice>>>);

impl Notices {
	/// たまった通知をすべて取り出す。
	pub fn take(&self) -> Vec<Notice> {
		std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
	}

	/// 通知を足す。それまで空だったかを返す。
	fn push(&self, notice: Notice) -> bool {
		let mut notices = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		let was_empty = notices.is_empty();

		notices.push(notice);
		was_empty
	}
}

/// 一つの再生の通知を受け取る COM の部品。
///
/// `windows` クレートの `implement` は `windows-core` への直接の依存を求めるため、関数の表を自分で
/// 書く。先頭の `table` を指すポインターが、COM の参照になる。
#[repr(C)]
struct Listener {
	table: &'static IMFMediaEngineNotify_Vtbl,
	/// 参照の数。0 になったら破棄する。
	count: AtomicU32,
	id: u64,
	/// 起こすウィンドウの番号。別のスレッドへ数値として渡す。
	window: isize,
	notices: Notices,
}

/// COM が呼ぶ関数の表。
static TABLE: IMFMediaEngineNotify_Vtbl = IMFMediaEngineNotify_Vtbl {
	base__: IUnknown_Vtbl {
		QueryInterface: query_interface,
		AddRef: add_reference,
		Release: release,
	},
	EventNotify: event_notify,
};

/// 番号 `id` の再生の通知を `notices` にためる部品を作る。
pub fn listener(id: u64, window: HWND, notices: Notices) -> IMFMediaEngineNotify {
	let listener = Box::new(Listener {
		table: &TABLE,
		count: AtomicU32::new(1),
		id,
		window: window.0 as isize,
		notices,
	});

	// SAFETY: 先頭に関数の表を持つ repr(C) の値で、最初の参照を返す値が所有する。破棄は release が
	// 一度だけ行う。中身は Send かつ Sync なので、どのスレッドから呼ばれてもよい。
	unsafe { IMFMediaEngineNotify::from_raw(Box::into_raw(listener).cast()) }
}

/// 対応する種類なら、参照を増やして渡す。
///
/// # Safety
///
/// `this` は [`listener`] が作った部品、`id` と `result` は COM の決まりに従う値であること。
unsafe extern "system" fn query_interface(
	this: *mut c_void,
	id: *const GUID,
	result: *mut *mut c_void,
) -> HRESULT {
	if id.is_null() || result.is_null() {
		return E_POINTER;
	}

	// SAFETY: null でないことは確かめた。有効であることは呼び出し条件による。
	unsafe {
		let id = *id;

		// どのスレッドからも直接呼べるので、COM の橋渡しを要らないと答える。
		if id == IUnknown::IID || id == IMFMediaEngineNotify::IID || id == IAgileObject::IID {
			add_reference(this);
			*result = this;
			return S_OK;
		}

		*result = std::ptr::null_mut();
	}

	E_NOINTERFACE
}

/// 参照を増やす。
///
/// # Safety
///
/// `this` は [`listener`] が作り、まだ破棄していない部品であること。
unsafe extern "system" fn add_reference(this: *mut c_void) -> u32 {
	// SAFETY: 呼び出し条件のとおり有効で、共有参照しか作らない。
	let listener = unsafe { &*this.cast::<Listener>() };

	listener.count.fetch_add(1, Ordering::Relaxed) + 1
}

/// 参照を減らし、なくなったら破棄する。
///
/// # Safety
///
/// `this` は [`listener`] が作った部品で、呼び出し元が参照を一つ持っていること。
unsafe extern "system" fn release(this: *mut c_void) -> u32 {
	// SAFETY: 呼び出し元が参照を持つので、減らし終えるまで有効である。
	let rest = unsafe { &*this.cast::<Listener>() }
		.count
		.fetch_sub(1, Ordering::AcqRel)
		- 1;

	if rest == 0 {
		// SAFETY: 最後の参照を手放したので、ほかに使う者はいない。作ったときの Box に戻して破棄する。
		drop(unsafe { Box::from_raw(this.cast::<Listener>()) });
	}

	rest
}

/// 通知をためて、画面のスレッドを起こす。
///
/// # Safety
///
/// `this` は [`listener`] が作り、まだ破棄していない部品であること。
unsafe extern "system" fn event_notify(
	this: *mut c_void,
	event: u32,
	detail: usize,
	_: u32,
) -> HRESULT {
	// SAFETY: 呼び出し条件のとおり有効で、共有参照しか作らない。
	let listener = unsafe { &*this.cast::<Listener>() };
	let is_first = listener.notices.push(Notice {
		id: listener.id,
		event,
		detail,
	});

	// 残っていれば、先に送ったメッセージでまとめて取り出される。
	if is_first {
		// SAFETY: 番号だけを使い、内容には触れない。閉じた後なら失敗するだけである。
		let _ = unsafe {
			PostMessageW(
				Some(HWND(listener.window as *mut c_void)),
				WM_MEDIA,
				WPARAM(0),
				LPARAM(0),
			)
		};
	}

	S_OK
}
