//! コモン コントロール (comctl32) の準備。
//!
//! 今の Windows の見た目になる第 6 版は、実行ファイルのマニフェストで指定する (build.rs)。
//! 指定のない実行ファイルでは古い版が読まれるので、版を確かめ、古ければ OS の部品を使わない。

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, DeleteObject, HFONT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::{
	ICC_BAR_CLASSES, ICC_DATE_CLASSES, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, ICC_UPDOWN_CLASS,
	INITCOMMONCONTROLSEX, InitCommonControlsEx, TASKDIALOGCONFIG,
};
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
	NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SendMessageW, WM_SETFONT,
};
use windows::core::{BOOL, HRESULT, s, w};

/// `TaskDialogIndirect` の形。
pub type TaskDialog =
	unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// 部品の種類を登録し、第 6 版だけにある関数を返す。古い版なら `None`。
///
/// 普通に呼び出すと、古い版しか読めない実行ファイルが起動できなくなるので、実行時に探す。
pub fn task_dialog() -> Option<TaskDialog> {
	static FOUND: OnceLock<Option<TaskDialog>> = OnceLock::new();

	*FOUND.get_or_init(|| {
		let classes = INITCOMMONCONTROLSEX {
			dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
			dwICC: ICC_BAR_CLASSES
				| ICC_DATE_CLASSES
				| ICC_PROGRESS_CLASS
				| ICC_STANDARD_CLASSES
				| ICC_UPDOWN_CLASS,
		};

		// SAFETY: 引数は呼び出しの間有効である。関数の形は、公開された TaskDialogIndirect の
		// 宣言と同じで、comctl32 はプロセスの終わりまで読まれたままになる。
		unsafe {
			if !InitCommonControlsEx(&classes).as_bool() {
				return None;
			}

			let library = GetModuleHandleW(w!("comctl32.dll")).ok()?;
			let found = GetProcAddress(library, s!("TaskDialogIndirect"))?;

			Some(std::mem::transmute::<
				unsafe extern "system" fn() -> isize,
				TaskDialog,
			>(found))
		}
	})
}

/// OS がメッセージに使う文字の書式。破棄すると解放する。
pub struct Font(HFONT);

impl Font {
	/// 倍率に合う大きさで作る。読めなければ `None`。
	pub fn message(dpi: u32) -> Option<Self> {
		let size = size_of::<NONCLIENTMETRICSW>() as u32;
		let mut metrics = NONCLIENTMETRICSW {
			cbSize: size,
			..Default::default()
		};

		// SAFETY: 書き込み先は、cbSize を設定した有効な NONCLIENTMETRICSW である。
		unsafe {
			SystemParametersInfoForDpi(
				SPI_GETNONCLIENTMETRICS.0,
				size,
				Some((&raw mut metrics).cast::<c_void>()),
				0,
				dpi,
			)
			.ok()?;

			let font = CreateFontIndirectW(&metrics.lfMessageFont);

			(!font.is_invalid()).then_some(Self(font))
		}
	}

	/// 書式の番号。この値を破棄するまで使える。
	pub fn handle(&self) -> HFONT {
		self.0
	}

	/// 部品の文字をこの書式にする。部品より長く保持すること。
	pub fn apply(&self, window: HWND) {
		// SAFETY: 自分が作った部品に、有効な書式の番号を渡すだけである。
		unsafe {
			SendMessageW(
				window,
				WM_SETFONT,
				Some(WPARAM(self.0.0 as usize)),
				Some(LPARAM(1)),
			);
		}
	}
}

impl Drop for Font {
	/// 書式を解放する。
	fn drop(&mut self) {
		// SAFETY: この値だけが所有し、使う部品は先に破棄されている。
		let _ = unsafe { DeleteObject(self.0.into()) };
	}
}

/// `&` を下線の印にせず、そのまま見せる文字にする。
pub fn plain_label(text: &str) -> String {
	text.replace('&', "&&").replace('\t', " ")
}
