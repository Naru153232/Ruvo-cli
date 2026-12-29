//! GStreamer の関数を実行時に読み込む。
//!
//! ビルドに開発用のファイルを求めず、入っていない環境でもアプリを起動できるようにする。型と番号は
//! GStreamer 1.0 の公開された宣言と同じで、1.x の間は変わらない。

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::marker::PhantomData;
use std::ptr::null_mut;
use std::sync::OnceLock;

use libloading::Library;

/// GStreamer と GLib が持つ値へのポインター。
pub type Raw = *mut c_void;

/// `GstState` のうち使うもの。
pub const STATE_NULL: c_int = 1;
pub const STATE_PAUSED: c_int = 3;
pub const STATE_PLAYING: c_int = 4;

/// `GstStateChangeReturn` のうち使うもの。
pub const CHANGE_FAILURE: c_int = 0;
pub const CHANGE_ASYNC: c_int = 2;
pub const CHANGE_NO_PREROLL: c_int = 3;

/// `GST_FORMAT_TIME`。単位はナノ秒。
pub const FORMAT_TIME: c_int = 3;
/// 途中のデータを捨てて、正確な位置へ移る指定。
pub const SEEK_FLUSH_ACCURATE: c_int = 1 | 2;
/// 移る位置の決め方。変えないか、先頭からの位置にする。
pub const SEEK_NONE: c_int = 0;
pub const SEEK_SET: c_int = 1;

/// `GstMessageType` のうち使うもの。
pub const MESSAGE_EOS: c_uint = 1;
pub const MESSAGE_ERROR: c_uint = 1 << 1;
pub const MESSAGE_WARNING: c_uint = 1 << 2;
pub const MESSAGE_BUFFERING: c_uint = 1 << 5;
pub const MESSAGE_CLOCK_LOST: c_uint = 1 << 11;

/// `GST_CORE_ERROR_MISSING_PLUGIN` と `GST_STREAM_ERROR_CODEC_NOT_FOUND`。
const CORE_MISSING_PLUGIN: c_int = 12;
const STREAM_CODEC_NOT_FOUND: c_int = 6;

/// `GError` の先頭。
#[repr(C)]
struct GError {
	domain: u32,
	code: c_int,
	message: *mut c_char,
}

/// `GstMessage` の先頭。`GstMiniObject` の後に種類がある。
#[repr(C)]
struct MessageHead {
	kind: usize,
	counts: [c_int; 2],
	flags: c_uint,
	functions: [Raw; 3],
	private_count: c_uint,
	private_data: Raw,
	message: c_uint,
}

/// `g_object_set`。属性の名前と値を並べ、null で終える。
type SetObject = unsafe extern "C" fn(Raw, *const c_char, ...);

/// 宣言した関数をライブラリーから取り出す構造体を作る。
macro_rules! functions {
	($($library:ident { $($name:ident: fn($($argument:ty),*) $(-> $result:ty)?;)* })*) => {
		/// 読み込んだ関数。
		pub struct Gst {
			$($(pub $name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*)*
			/// 引数の数と型が属性の名前で変わる関数。
			set_object: SetObject,
		}

		impl Gst {
			/// 関数をすべて取り出す。一つでもなければ `None`。
			///
			/// # Safety
			///
			/// 渡すものは、それぞれの名前の本物のライブラリーで、終了まで解放しないこと。
			unsafe fn read(gobject: &Library, $($library: &Library),*) -> Option<Self> {
				// SAFETY: 型は公開された宣言と同じにしてある。有効な期間は呼び出し条件による。
				unsafe {
					Some(Self {
						$($($name: *$library
							.get(concat!(stringify!($name), "\0").as_bytes())
							.ok()?,)*)*
						set_object: *gobject.get::<SetObject>(b"g_object_set\0").ok()?,
					})
				}
			}
		}
	};
}

functions! {
	core {
		gst_init_check: fn(Raw, Raw, *mut Raw) -> c_int;
		gst_element_factory_find: fn(*const c_char) -> Raw;
		gst_element_factory_make: fn(*const c_char, *const c_char) -> Raw;
		gst_parse_bin_from_description: fn(*const c_char, c_int, *mut Raw) -> Raw;
		gst_bin_get_by_name: fn(Raw, *const c_char) -> Raw;
		gst_object_ref_sink: fn(Raw) -> Raw;
		gst_object_unref: fn(Raw);
		gst_mini_object_unref: fn(Raw);
		gst_element_get_bus: fn(Raw) -> Raw;
		gst_bus_pop: fn(Raw) -> Raw;
		gst_element_set_state: fn(Raw, c_int) -> c_int;
		gst_element_get_state: fn(Raw, *mut c_int, *mut c_int, u64) -> c_int;
		gst_element_query_duration: fn(Raw, c_int, *mut i64) -> c_int;
		gst_element_query_position: fn(Raw, c_int, *mut i64) -> c_int;
		gst_element_seek: fn(Raw, f64, c_int, c_int, c_int, i64, c_int, i64) -> c_int;
		gst_message_parse_error: fn(Raw, *mut *mut c_void, *mut *mut c_char);
		gst_message_parse_warning: fn(Raw, *mut *mut c_void, *mut *mut c_char);
		gst_message_parse_buffering: fn(Raw, *mut c_int);
		gst_core_error_quark: fn() -> u32;
		gst_stream_error_quark: fn() -> u32;
		gst_sample_get_caps: fn(Raw) -> Raw;
		gst_sample_get_buffer: fn(Raw) -> Raw;
		gst_caps_get_structure: fn(Raw, c_uint) -> Raw;
		gst_structure_get_int: fn(Raw, *const c_char, *mut c_int) -> c_int;
		gst_buffer_get_size: fn(Raw) -> usize;
		gst_buffer_extract: fn(Raw, usize, Raw, usize) -> usize;
	}
	app {
		gst_app_sink_try_pull_sample: fn(Raw, u64) -> Raw;
		gst_app_sink_try_pull_preroll: fn(Raw, u64) -> Raw;
	}
	glib {
		g_error_free: fn(Raw);
	}
}

/// 一度だけ読み込む。GStreamer がなければ `None` のままにする。
pub fn library() -> Option<&'static Gst> {
	static LIBRARY: OnceLock<Option<Gst>> = OnceLock::new();

	LIBRARY.get_or_init(load).as_ref()
}

/// 共有ライブラリーを開いて初期化する。
fn load() -> Option<Gst> {
	// SAFETY: 名前と版で決まる OS のライブラリーを開く。初期化の処理は、どのスレッドで動いてもよい。
	let open = |name: &str| unsafe { Library::new(name) }.ok();
	let core = open("libgstreamer-1.0.so.0")?;
	let app = open("libgstapp-1.0.so.0")?;
	let glib = open("libglib-2.0.so.0")?;
	let gobject = open("libgobject-2.0.so.0")?;
	// SAFETY: 上で開いたライブラリーを渡す。下で解放しないようにする。
	let gst = unsafe { Gst::read(&gobject, &core, &app, &glib) };

	// GStreamer は自分のスレッドを持つので、関数がそろわなくても、開いたものは解放しない。
	std::mem::forget([core, app, glib, gobject]);

	let gst = gst?;
	let mut error = null_mut();
	// SAFETY: 引数を渡さず、失敗の理由だけを受け取る。
	let is_ready = unsafe { (gst.gst_init_check)(null_mut(), null_mut(), &mut error) } != 0;

	if !error.is_null() {
		// SAFETY: 受け取った理由を一度だけ解放する。
		unsafe { (gst.g_error_free)(error) };
	}

	is_ready.then_some(gst)
}

impl Gst {
	/// 部品が入っているかを調べる。
	pub fn has(&self, name: &CStr) -> bool {
		// SAFETY: 名前は呼び出しの間有効で、受け取った参照は一度だけ手放す。
		unsafe {
			let factory = (self.gst_element_factory_find)(name.as_ptr());

			if factory.is_null() {
				return false;
			}

			(self.gst_object_unref)(factory);
			true
		}
	}

	/// 部品を作る。所有者の決まっていない参照を返すので、属性に渡すか `gst_object_ref_sink` で受け取る。
	pub fn make(&self, name: &CStr) -> Option<Raw> {
		// SAFETY: 名前は呼び出しの間有効である。
		let element = unsafe { (self.gst_element_factory_make)(name.as_ptr(), std::ptr::null()) };

		(!element.is_null()).then_some(element)
	}

	/// 属性を一つ書き換える。
	///
	/// # Safety
	///
	/// `object` は有効で、`name` の属性の型が `value` と同じであること。
	pub unsafe fn set(&self, object: Raw, name: &CStr, value: Value<'_>) {
		let end = null_mut::<c_void>();

		// SAFETY: 型が合うことは呼び出し条件による。値は GStreamer が写すか、参照を増やす。
		unsafe {
			let set = self.set_object;

			match value {
				Value::Text(text) => set(object, name.as_ptr(), text.as_ptr(), end),
				Value::Number(number) => set(object, name.as_ptr(), number, end),
				Value::Flag(flag) => set(object, name.as_ptr(), c_int::from(flag), end),
				Value::Flags(flags) => set(object, name.as_ptr(), flags, end),
				Value::Object(value, _) => set(object, name.as_ptr(), value, end),
			}
		}
	}

	/// 種類を返す。
	///
	/// # Safety
	///
	/// `message` は、まだ手放していない `GstMessage` であること。
	pub unsafe fn message_kind(&self, message: Raw) -> c_uint {
		// SAFETY: 有効であることは呼び出し条件による。先頭の並びは公開された宣言と同じである。
		unsafe { (*message.cast::<MessageHead>()).message }
	}

	/// 失敗か警告が、必要な部品がないためのものかを返す。
	///
	/// # Safety
	///
	/// `message` は、まだ手放していない失敗か警告の `GstMessage` であること。
	pub unsafe fn is_missing_plugin(&self, message: Raw) -> bool {
		let mut error = null_mut();

		// SAFETY: 有効であることは呼び出し条件による。受け取った理由は、読んだ後に一度だけ解放する。
		unsafe {
			if self.message_kind(message) == MESSAGE_ERROR {
				(self.gst_message_parse_error)(message, &mut error, null_mut());
			} else {
				(self.gst_message_parse_warning)(message, &mut error, null_mut());
			}

			if error.is_null() {
				return false;
			}

			let GError { domain, code, .. } = *error.cast::<GError>();

			(self.g_error_free)(error);
			(domain, code) == ((self.gst_core_error_quark)(), CORE_MISSING_PLUGIN)
				|| (domain, code) == ((self.gst_stream_error_quark)(), STREAM_CODEC_NOT_FOUND)
		}
	}
}

/// 属性に書く値。
pub enum Value<'a> {
	Text(&'a CStr),
	Number(f64),
	Flag(bool),
	Flags(c_uint),
	Object(Raw, PhantomData<&'a ()>),
}
