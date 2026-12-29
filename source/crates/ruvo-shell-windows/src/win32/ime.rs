//! 入力メソッド（IMM32）を Engine につなぐ。
//!
//! 主な機能
//! - 変換中の文字の表示、確定、取り消し
//! - 候補を出す位置と、変換を使えるかの切り替え
//!
//! 変換中の文字は OS の窓に出さず、Engine が欄の中に描く。文字と選択範囲は Engine が持ち、
//! ここには複製しない。Engine には UTF-16 の位置で渡す。

use std::ffi::c_void;
use std::ops::Range;

use ruvo_platform::TextInput;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::Ime::{
	ATTR_TARGET_CONVERTED, ATTR_TARGET_NOTCONVERTED, CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT,
	COMPOSITIONFORM, CPS_CANCEL, GCS_COMPATTR, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC,
	IACE_DEFAULT, IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmAssociateContextEx,
	ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
	ImmSetCandidateWindow, ImmSetCompositionWindow, NI_COMPOSITIONSTR,
};
use windows::Win32::UI::WindowsAndMessaging::{
	DefWindowProcW, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT,
	WM_IME_STARTCOMPOSITION,
};

use super::window::Window;

/// ウィンドウの入力メソッドの状態。破棄すると OS に返す。
struct Context {
	window: HWND,
	handle: HIMC,
}

impl Context {
	/// ウィンドウの状態を借りる。変換を使えない間は `None`。
	fn open(window: HWND) -> Option<Self> {
		// SAFETY: 自分のウィンドウについて借り、Drop で必ず返す。
		let handle = unsafe { ImmGetContext(window) };

		(!handle.is_invalid()).then_some(Self { window, handle })
	}

	/// 文字や属性を読む。`kind` で何を読むかを選ぶ。
	fn read<T: Copy + Default>(&self, kind: IME_COMPOSITION_STRING) -> Vec<T> {
		// SAFETY: 1回目は大きさだけを聞く。2回目は、その大きさの領域に書かせる。
		unsafe {
			let size = ImmGetCompositionStringW(self.handle, kind, None, 0);
			let Ok(size) = usize::try_from(size) else {
				return Vec::new();
			};
			let mut buffer = vec![T::default(); size / size_of::<T>()];
			let bytes = size_of_val(&*buffer) as u32;
			let written = ImmGetCompositionStringW(
				self.handle,
				kind,
				Some(buffer.as_mut_ptr().cast::<c_void>()),
				bytes,
			);

			buffer.truncate(usize::try_from(written).unwrap_or(0) / size_of::<T>());
			buffer
		}
	}

	/// 変換中の文字の中のキャレットの位置を UTF-16 で返す。
	fn cursor(&self) -> usize {
		// SAFETY: 書き込み先を渡さず、位置だけを返してもらう。
		let cursor = unsafe { ImmGetCompositionStringW(self.handle, GCS_CURSORPOS, None, 0) };

		usize::try_from(cursor).unwrap_or(0)
	}

	/// 変換中の文字を捨てさせる。
	fn cancel(&self) {
		// SAFETY: 借りている状態に知らせるだけで、メモリには触れない。
		let _ = unsafe { ImmNotifyIME(self.handle, NI_COMPOSITIONSTR, CPS_CANCEL, 0) };
	}

	/// 変換中の文字と候補を、キャレットの近くに出させる。物理ピクセルで渡す。
	fn place(&self, caret: RECT) {
		let composition = COMPOSITIONFORM {
			dwStyle: CFS_POINT,
			ptCurrentPos: POINT {
				x: caret.left,
				y: caret.top,
			},
			..Default::default()
		};
		// 候補がキャレットの行を隠さないように、その範囲を避けてもらう。
		let candidate = CANDIDATEFORM {
			dwIndex: 0,
			dwStyle: CFS_EXCLUDE,
			ptCurrentPos: POINT {
				x: caret.left,
				y: caret.bottom,
			},
			rcArea: caret,
		};

		// SAFETY: どちらの値も呼び出しの間有効である。
		unsafe {
			let _ = ImmSetCompositionWindow(self.handle, &composition);
			let _ = ImmSetCandidateWindow(self.handle, &candidate);
		}
	}
}

impl Drop for Context {
	/// 借りた状態を返す。
	fn drop(&mut self) {
		// SAFETY: open で借りたものを一度だけ返す。
		let _ = unsafe { ImmReleaseContext(self.window, self.handle) };
	}
}

/// 変換を使える欄かを返す。パスワードの欄では使わない。
fn uses_ime(input: TextInput) -> bool {
	!input.secure
}

/// 変換の対象の文節を返す。属性がなければ、キャレットの位置を返す。
fn target(attributes: &[u8], cursor: usize) -> Range<usize> {
	let is_target = |attribute: &u8| {
		matches!(
			u32::from(*attribute),
			ATTR_TARGET_CONVERTED | ATTR_TARGET_NOTCONVERTED
		)
	};
	let Some(start) = attributes.iter().position(is_target) else {
		return cursor..cursor;
	};
	let length = attributes[start..]
		.iter()
		.position(|attribute| !is_target(attribute));

	start..length.map_or(attributes.len(), |length| start + length)
}

impl Window {
	/// 入力メソッドのメッセージなら処理する。違えば `None`。
	pub fn ime_message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
		match message {
			// 変換中の文字を出す OS の窓を使わない。候補の窓は残す。
			WM_IME_SETCONTEXT => {
				let shown = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));

				// SAFETY: 自分のウィンドウのメッセージを、標準の処理に渡す。
				return Some(unsafe { DefWindowProcW(self.handle.get(), message, wparam, shown) });
			}
			WM_IME_STARTCOMPOSITION => self.move_ime(),
			// 標準の処理に渡すと、確定した文字が WM_CHAR でも届いて二重になる。
			WM_IME_COMPOSITION => self.composition(lparam.0 as u32),
			WM_IME_ENDCOMPOSITION => self.compose("", 0..0),
			_ => return None,
		}

		Some(LRESULT(0))
	}

	/// 変換の途中経過を受け取る。確定した文字と、続く変換中の文字が一度に届くことがある。
	fn composition(&self, changes: u32) {
		let Some(context) = Context::open(self.handle.get()) else {
			return;
		};
		let has = |kind: IME_COMPOSITION_STRING| changes & kind.0 != 0;
		let result: Vec<u16> = if has(GCS_RESULTSTR) {
			context.read(GCS_RESULTSTR)
		} else {
			Vec::new()
		};
		let composing: Option<(Vec<u16>, Range<usize>)> = has(GCS_COMPSTR).then(|| {
			let units: Vec<u16> = context.read(GCS_COMPSTR);
			let cursor = if has(GCS_CURSORPOS) {
				context.cursor()
			} else {
				units.len()
			};
			let attributes: Vec<u8> = if has(GCS_COMPATTR) {
				context.read(GCS_COMPATTR)
			} else {
				Vec::new()
			};

			let selected = target(&attributes, cursor.min(units.len()));

			(units, selected)
		});

		// Engine が IME を呼び返してもよいように、先に返しておく。
		drop(context);

		if !result.is_empty() {
			self.commit(&String::from_utf16_lossy(&result));
		}

		match composing {
			Some((units, selected)) => self.compose(&String::from_utf16_lossy(&units), selected),
			// 何も変わらない知らせは、変換の取り消しを表す。
			None if changes == 0 => self.compose("", 0..0),
			None => {}
		}
	}

	/// 確定した文字を入れる。変換中の文字があれば、それと置き換える。
	fn commit(&self, text: &str) {
		if self.input.get().is_none() {
			return;
		}

		let length = text.encode_utf16().count();

		if self.composing.replace(false) {
			self.drive(|host| {
				host.engine.set_composing(text, length..length);
				host.engine.finish_composing();
			});
		} else {
			self.drive(|host| host.engine.replace_text(None, text));
		}
	}

	/// 変換中の文字を差し替える。空の文字は、変換の取り消しになる。
	fn compose(&self, text: &str, selected: Range<usize>) {
		// 変換していないときの空の知らせを渡すと、選択中の文字を消してしまう。
		if self.input.get().is_none() || (text.is_empty() && !self.composing.get()) {
			return;
		}

		// アプリが変換をやめさせたことを `drive` の後で調べるので、先に決めておく。
		self.composing.set(!text.is_empty());
		self.drive(|host| host.engine.set_composing(text, selected));
	}

	/// 変換中なら今の文字で確定し、IME の側の文字は捨てさせる。クリックの前に呼ぶ。
	pub fn commit_composing(&self) {
		if self.composing.replace(false) {
			self.drive(|host| host.engine.finish_composing());
			self.cancel_ime();
		}
	}

	/// Engine が変換を終わらせていたら、IME にも伝える。
	///
	/// フォーカスの移動や、アプリが欄の文字を書き換えたときにあたる。Engine を借りていない
	/// ときに呼ぶ。
	pub fn sync_composing(&self) {
		if !self.composing.get() {
			return;
		}

		let continues = self.host.try_borrow().map_or(true, |host| {
			host.as_ref().is_some_and(|host| {
				let state = host.engine.text_input_state();

				state.is_some_and(|state| state.composing.is_some())
			})
		});

		if !continues {
			self.composing.set(false);
			self.cancel_ime();
		}
	}

	/// IME の側の変換中の文字を捨てさせる。
	fn cancel_ime(&self) {
		if let Some(context) = Context::open(self.handle.get()) {
			context.cancel();
		}
	}

	/// 編集中の欄を切り替える。パスワードの欄と、欄がないときは変換を使えないようにする。
	pub fn set_input(&self, input: Option<TextInput>) {
		let before = self.input.replace(input).is_some_and(uses_ime);
		let after = input.is_some_and(uses_ime);

		if before != after {
			self.enable_ime(after);
		}

		if after {
			self.move_ime();
		}
	}

	/// 変換を使えるかを切り替える。
	pub fn enable_ime(&self, enabled: bool) {
		let flags = if enabled { IACE_DEFAULT } else { 0 };

		// SAFETY: 自分のウィンドウに、標準の状態か、状態なしを結び付ける。
		let _ = unsafe { ImmAssociateContextEx(self.handle.get(), HIMC::default(), flags) };
	}

	/// 候補を出す位置を、キャレットに合わせる。
	fn move_ime(&self) {
		let Some(input) = self.input.get() else {
			return;
		};
		let scale = self.scale();
		let physical = |length: f32| (length * scale).round() as i32;
		let caret = input.caret;
		let left = physical(caret.x);
		let top = physical(caret.y);
		let area = RECT {
			left,
			top,
			right: left + physical(caret.width).max(1),
			bottom: top + physical(caret.height).max(1),
		};

		if let Some(context) = Context::open(self.handle.get()) {
			context.place(area);
		}
	}
}
