//! 操作部品と、それを切り抜くウィンドウのメッセージの処理。

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{COMBOBOXINFO, GetComboBoxInfo};
use windows::Win32::UI::Input::KeyboardAndMouse::{
	GetFocus, SetFocus, VK_ESCAPE, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::super::window::{Window, high, low};
use super::part::Focus;

/// 切り抜くウィンドウの種類の名前。
pub const CLASS: PCWSTR = w!("RuvoControl");

/// 候補の欄の中の入力欄までを含めた、部品から切り抜くウィンドウまでの深さ。
const DEPTH: usize = 3;

/// 切り抜くウィンドウの種類を、一度だけ登録する。
pub fn register() -> bool {
	static REGISTERED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

	// SAFETY: 登録する値と文字列は呼び出しの間有効で、関数はプログラムの終了まで残る。
	*REGISTERED.get_or_init(|| unsafe {
		GetModuleHandleW(None).is_ok_and(|instance| {
			RegisterClassExW(&WNDCLASSEXW {
				cbSize: size_of::<WNDCLASSEXW>() as u32,
				lpfnWndProc: Some(clip_procedure),
				hInstance: instance.into(),
				lpszClassName: CLASS,
				..Default::default()
			}) != 0
		})
	})
}

/// 部品か、その中の入力欄から、切り抜くウィンドウを探す。
pub fn clip_of(window: HWND) -> Option<HWND> {
	let mut name = [0u16; 16];
	let mut current = window;

	for _ in 0..DEPTH {
		// SAFETY: 無効なウィンドウなら失敗し、書き込み先の長さはスライスが伝える。
		let length = unsafe {
			current = GetParent(current).ok()?;
			GetClassNameW(current, &mut name)
		};

		// SAFETY: 名前は、終わりの印のある静的な文字列である。
		if name[..usize::try_from(length).ok()?] == *unsafe { CLASS.as_wide() } {
			return Some(current);
		}
	}

	None
}

/// 切り抜くウィンドウから、アプリのウィンドウの状態を返す。閉じた後なら `None`。
///
/// # Safety
///
/// `clip` は [`CLASS`] のウィンドウで、メインスレッドで呼ぶこと。
unsafe fn owner<'a>(clip: HWND) -> Option<&'a Window> {
	// SAFETY: 親は必ずアプリのウィンドウで、その GWLP_USERDATA には、破棄されるまで有効な
	// Window だけが入る。破棄が始まると null になる。
	unsafe {
		let parent = GetParent(clip).ok()?;

		(GetWindowLongPtrW(parent, GWLP_USERDATA) as *const Window).as_ref()
	}
}

/// 部品か、その中の入力欄が、キーボードの入力先になっているかを返す。
pub fn has_focus(part: HWND) -> bool {
	// SAFETY: このスレッドの入力先と、ウィンドウの親子の関係を調べるだけである。
	unsafe {
		let focus = GetFocus();

		!focus.is_invalid() && (focus == part || IsChild(part, focus).as_bool())
	}
}

/// 部品が入力先になっていれば、アプリのウィンドウに返す。
pub fn return_focus(part: HWND) {
	// SAFETY: 部品を置いたアプリのウィンドウに、入力先を移すだけである。
	unsafe {
		if has_focus(part)
			&& let Some(clip) = clip_of(part)
			&& let Ok(window) = GetParent(clip)
		{
			let _ = SetFocus(Some(window));
		}
	}
}

/// 部品のメッセージを、アプリの処理が先に受け取るようにする。候補の欄は、中の入力欄も含む。
pub fn intercept(part: HWND) {
	let mut info = COMBOBOXINFO {
		cbSize: size_of::<COMBOBOXINFO>() as u32,
		..Default::default()
	};

	// SAFETY: 書き込み先は、大きさを設定した有効な値である。候補の欄でなければ失敗する。
	let has_inner = unsafe { GetComboBoxInfo(part, &mut info) }.is_ok()
		&& !info.hwndItem.is_invalid()
		&& info.hwndItem != part;

	for window in [Some(part), has_inner.then_some(info.hwndItem)]
		.into_iter()
		.flatten()
	{
		// SAFETY: 元の処理の番号を先に預けてから、同じ形の関数に差し替える。部品はこの
		// スレッドだけが使う。GWLP_USERDATA は、部品を使う側に任されている領域である。
		unsafe {
			let original = GetWindowLongPtrW(window, GWLP_WNDPROC);

			SetWindowLongPtrW(window, GWLP_USERDATA, original);
			SetWindowLongPtrW(window, GWLP_WNDPROC, part_procedure as *const () as isize);
		}
	}
}

/// 切り抜くウィンドウのメッセージを処理する。
///
/// # Safety
///
/// OS だけが、登録した種類のウィンドウについて、作成したスレッドで呼ぶこと。
unsafe extern "system" fn clip_procedure(
	handle: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> LRESULT {
	// SAFETY: 切り抜くウィンドウに届いた引数を、変えずに渡す。
	unsafe {
		owner(handle)
			.and_then(|window| window.control_message(handle, message, wparam, lparam))
			.unwrap_or_else(|| DefWindowProcW(handle, message, wparam, lparam))
	}
}

/// マウスの位置を、部品の座標からアプリのウィンドウの座標に直す。
///
/// # Safety
///
/// 2つとも、このスレッドが作ったウィンドウであること。
unsafe fn moved(from: HWND, to: HWND, lparam: LPARAM) -> LPARAM {
	let part = |value: u32| i32::from(value as u16 as i16);
	let mut point = [POINT {
		x: part(low(lparam.0 as usize)),
		y: part(high(lparam.0 as usize)),
	}];

	// SAFETY: 書き込み先は有効な POINT の並びである。
	unsafe { MapWindowPoints(Some(from), Some(to), &mut point) };

	let [POINT { x, y }] = point;

	LPARAM((y as u16 as isize) << 16 | x as u16 as isize)
}

/// 部品より先にメッセージを受け取り、アプリのウィンドウが受け持つものを渡す。
///
/// # Safety
///
/// OS だけが、[`intercept`] で差し替えた部品について、作成したスレッドで呼ぶこと。
unsafe extern "system" fn part_procedure(
	handle: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> LRESULT {
	// SAFETY: GWLP_USERDATA には、差し替える前の処理の番号だけが入る。届いた引数は変えずに渡す。
	unsafe {
		let original: WNDPROC = std::mem::transmute(GetWindowLongPtrW(handle, GWLP_USERDATA));
		let call = || CallWindowProcW(original, handle, message, wparam, lparam);
		let Some((clip, owner)) = clip_of(handle).and_then(|clip| Some((clip, owner(clip)?)))
		else {
			return call();
		};
		let window = owner.handle.get();
		let focus = owner.control_focus(clip).unwrap_or(Focus::Press);
		let key = wparam.0 as u16;
		let is_leaving = key == VK_TAB.0 || key == VK_ESCAPE.0;

		match message {
			// スライダーの上でも、画面をスクロールする。位置は画面全体の座標なので、そのまま渡せる。
			WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
				return SendMessageW(window, message, Some(wparam), Some(lparam));
			}
			WM_RBUTTONDOWN | WM_MBUTTONDOWN if focus != Focus::Keep => {
				let lparam = moved(handle, window, lparam);

				return SendMessageW(window, message, Some(wparam), Some(lparam));
			}
			// 押している間に届いたキーも、アプリに渡す。
			WM_KEYDOWN | WM_SYSKEYDOWN if focus == Focus::Press => {
				let _ = PostMessageW(Some(window), message, wparam, lparam);

				return LRESULT(0);
			}
			// 欄から出るキーは、アプリの次の部品へ進むのにも使う。
			WM_KEYDOWN if focus == Focus::Keep && is_leaving => {
				return_focus(handle);
				let _ = PostMessageW(Some(window), message, wparam, lparam);

				return LRESULT(0);
			}
			WM_KEYDOWN if focus == Focus::Keep && key == VK_RETURN.0 => {
				owner.submit_control(clip);
			}
			// 1行の欄は、決定と移動のキーで警告音を鳴らす。
			WM_CHAR if focus == Focus::Keep && (is_leaving || key == VK_RETURN.0) => {
				return LRESULT(0);
			}
			_ => {}
		}

		let result = call();

		match message {
			// 押し終えたら、キーボードの入力先を戻す。
			WM_LBUTTONUP | WM_CANCELMODE if focus == Focus::Press => return_focus(handle),
			// 借りている間にほかのアプリへ移ると、アプリのウィンドウの入力先もなくなる。
			WM_KILLFOCUS if focus != Focus::Keep && wparam.0 != window.0 as usize => {
				SendMessageW(window, message, Some(wparam), Some(lparam));
			}
			WM_SETFOCUS | WM_KILLFOCUS if focus == Focus::Keep => owner.control_focus_moved(clip),
			_ => {}
		}

		result
	}
}
