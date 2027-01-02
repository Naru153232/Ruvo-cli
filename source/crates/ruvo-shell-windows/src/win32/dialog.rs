//! 警告、操作の一覧、メニュー、日付と時刻の選択を、OS の表示で出す。
//!
//! 警告と一覧はタスク ダイアログ、メニューはポップアップ メニューで出す。入力欄や暦の要るものは
//! dialog_form.rs で組み立て、色は dialog_color.rs で選ばせる。どれも閉じるまで戻らないので、Engine の処理が終わった次の番に開く。

use std::collections::VecDeque;

use ruvo_desktop::DialogOp;
use ruvo_platform::{
	DialogAnswer, DialogButton, DialogKind, DialogRequest, DialogRole, DialogSupport,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, S_OK, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Controls::{
	TASKDIALOG_BUTTON, TASKDIALOG_FLAGS, TASKDIALOG_NOTIFICATIONS, TASKDIALOGCONFIG,
	TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TDF_SIZE_TO_CONTENT,
	TDF_USE_COMMAND_LINKS, TDM_CLICK_BUTTON, TDM_ENABLE_BUTTON, TDN_CREATED,
};
use windows::Win32::UI::WindowsAndMessaging::{
	AppendMenuW, CreatePopupMenu, DestroyMenu, EndMenu, GetCursorPos, HMENU, IDCANCEL, MF_CHECKED,
	MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW, SendMessageW, SetForegroundWindow,
	TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_COMMAND, WM_NULL,
};
use windows::core::{HRESULT, HSTRING, PCWSTR};

use super::common_controls::{self, TaskDialog, plain_label};
use super::window::Window;
use super::{dialog_form, dialog_form::WM_DISMISS};

/// 頼まれた表示を開くよう、自分に知らせるメッセージ。
pub const WM_DIALOG: u32 = WM_APP + 7;

/// ボタンの番号に足す値。OS が使う小さい番号と重ならないようにする。
pub const FIRST_BUTTON: i32 = 100;

/// 開いている表示の種類。閉じ方が違う。
#[derive(Clone, Copy)]
pub enum Opened {
	/// 開き始めたが、まだウィンドウがない。
	Starting,
	Task(HWND),
	Form(HWND),
	/// OS が用意した普通のダイアログ。
	Common(HWND),
	Menu,
}

/// 開いている表示と、順番を待つ依頼。
#[derive(Default)]
pub struct Dialogs {
	waiting: VecDeque<Box<DialogRequest>>,
	/// 開いている表示の番号と種類。
	current: Option<(u32, Opened)>,
	/// 開いている表示を、答えずに閉じるよう頼まれたか。
	is_dismissed: bool,
}

/// 使える種類。古いコモン コントロールしか読めないときは、すべて Ruvo が描く。
pub fn support() -> DialogSupport {
	let ready = common_controls::task_dialog().is_some();

	DialogSupport {
		alert: ready,
		sheet: ready,
		menu: ready,
		date: ready,
		time: ready,
		month: false,
		color: ready,
		popover: false,
		steps: false,
	}
}

/// ボタンを並べる順。進む操作を先に、やめるボタンを最後に置く。
pub fn order(buttons: &[DialogButton]) -> Vec<usize> {
	let is_cancel = |index: &usize| buttons[*index].role == DialogRole::Cancel;
	let (last, mut first): (Vec<_>, Vec<_>) = (0..buttons.len()).partition(is_cancel);

	first.extend(last);
	first
}

/// Enter で選ぶボタン。元に戻せない操作は選ばない。
pub fn default_button(buttons: &[DialogButton]) -> Option<usize> {
	let find = |role| {
		buttons
			.iter()
			.position(|button| button.role == role && !button.disabled)
	};

	find(DialogRole::Normal).or_else(|| find(DialogRole::Cancel))
}

/// Esc か閉じるボタンの答え。やめるボタンがあれば、それを押したことにする。
pub fn cancel_button(buttons: &[DialogButton]) -> Option<usize> {
	buttons
		.iter()
		.position(|button| button.role == DialogRole::Cancel)
}

/// 空なら、文字を出さない指定にする。
fn optional(text: &HSTRING) -> PCWSTR {
	if text.is_empty() {
		PCWSTR::null()
	} else {
		PCWSTR(text.as_ptr())
	}
}

/// タスク ダイアログの出来事を受け取るのに要るもの。
struct TaskState<'a> {
	window: &'a Window,
	request: &'a DialogRequest,
}

/// ボタンに付ける番号を返す。やめるボタンは IDCANCEL にし、Esc と閉じる印を同じ扱いにする。
fn button_id(buttons: &[DialogButton], index: usize) -> i32 {
	if cancel_button(buttons) == Some(index) {
		IDCANCEL.0
	} else {
		FIRST_BUTTON + index as i32
	}
}

/// 作られたら、押せないボタンを止め、閉じる相手として覚える。
///
/// # Safety
///
/// `TaskDialogIndirect` だけが、[`Window::open_task`] の渡した `data` を付けて呼ぶこと。
unsafe extern "system" fn task_event(
	handle: HWND,
	event: TASKDIALOG_NOTIFICATIONS,
	_: WPARAM,
	_: LPARAM,
	data: isize,
) -> HRESULT {
	if event == TDN_CREATED {
		// SAFETY: 呼び出し元の open_task が、表示を閉じるまで保持している。
		let state = unsafe { &*(data as *const TaskState) };

		for (index, button) in state.request.buttons.iter().enumerate() {
			if button.disabled {
				// SAFETY: 開いているダイアログに、ボタンの番号だけを渡す。
				unsafe {
					SendMessageW(
						handle,
						TDM_ENABLE_BUTTON.0 as u32,
						Some(WPARAM(button_id(&state.request.buttons, index) as usize)),
						Some(LPARAM(0)),
					);
				}
			}
		}

		state.window.dialog_opened(Opened::Task(handle));
	}

	S_OK
}

impl Window {
	/// 依頼を順番に並べ、次の番に開くよう自分に知らせる。取り消しはすぐに行う。
	pub fn queue_dialogs(&self, operations: Vec<DialogOp>) {
		for operation in operations {
			match operation {
				DialogOp::Open(request) => {
					self.dialogs.borrow_mut().waiting.push_back(request);
					// SAFETY: 自分のウィンドウに番号だけを送る。
					let _ = unsafe {
						PostMessageW(Some(self.handle.get()), WM_DIALOG, WPARAM(0), LPARAM(0))
					};
				}
				DialogOp::Close(id) => self.close_dialog(id),
			}
		}
	}

	/// 並んでいる依頼を、1つずつ開く。開いている間に届いたものは、閉じた後に続けて開く。
	pub fn perform_dialogs(&self) {
		loop {
			let request = {
				let mut dialogs = self.dialogs.borrow_mut();

				if dialogs.current.is_some() {
					return;
				}

				let Some(request) = dialogs.waiting.pop_front() else {
					return;
				};

				dialogs.current = Some((request.id, Opened::Starting));
				dialogs.is_dismissed = false;
				request
			};

			// 閉じるまでの間、OS がメッセージを処理する。描画はタイマーで続ける。
			self.set_modal(true);
			let answer = self.open_dialog(&request);
			self.set_modal(false);

			let is_dismissed = {
				let mut dialogs = self.dialogs.borrow_mut();

				dialogs.current = None;
				dialogs.is_dismissed
			};

			if !is_dismissed {
				self.drive(|host| host.engine.answer_dialog(request.id, answer));
			}
		}
	}

	/// 種類に合う表示を開き、閉じるまで待つ。
	fn open_dialog(&self, request: &DialogRequest) -> DialogAnswer {
		let button = match request.kind {
			DialogKind::Menu => self.open_menu(request),
			DialogKind::Alert | DialogKind::Sheet if request.input.is_none() => {
				common_controls::task_dialog()
					.and_then(|function| self.open_task(function, request))
			}
			DialogKind::Color => return super::dialog_color::open(self, request),
			_ => return dialog_form::open(self, request),
		};

		DialogAnswer {
			button,
			text: String::new(),
		}
	}

	/// 開いた表示を覚える。その前に閉じるよう頼まれていれば、すぐに閉じる。
	pub fn dialog_opened(&self, opened: Opened) {
		let is_dismissed = {
			let mut dialogs = self.dialogs.borrow_mut();

			if let Some((_, current)) = &mut dialogs.current {
				*current = opened;
			}

			dialogs.is_dismissed
		};

		if is_dismissed {
			dismiss(opened);
		}
	}

	/// 答えずに閉じる。まだ開いていない依頼は取り消す。
	fn close_dialog(&self, id: u32) {
		let opened = {
			let mut dialogs = self.dialogs.borrow_mut();

			dialogs.waiting.retain(|request| request.id != id);

			let found = dialogs
				.current
				.filter(|(current, _)| *current == id)
				.map(|(_, opened)| opened);

			dialogs.is_dismissed |= found.is_some();
			found
		};

		if let Some(opened) = opened {
			dismiss(opened);
		}
	}

	/// タスク ダイアログを開き、押されたボタンの番号を返す。
	fn open_task(&self, function: TaskDialog, request: &DialogRequest) -> Option<usize> {
		let is_sheet = request.kind == DialogKind::Sheet;
		let order = order(&request.buttons);
		let labels: Vec<HSTRING> = order
			.iter()
			.map(|index| HSTRING::from(plain_label(&request.buttons[*index].label)))
			.collect();
		let buttons: Vec<TASKDIALOG_BUTTON> = order
			.iter()
			.zip(&labels)
			.map(|(index, label)| TASKDIALOG_BUTTON {
				nButtonID: button_id(&request.buttons, *index),
				pszButtonText: PCWSTR(label.as_ptr()),
			})
			.collect();
		let caption = HSTRING::from(self.title.borrow().as_str());
		let title = HSTRING::from(&request.title);
		let message = HSTRING::from(&request.message);
		let cancel = cancel_button(&request.buttons);
		let mut flags: TASKDIALOG_FLAGS = TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT;

		if request.cancelable || cancel.is_some() {
			flags |= TDF_ALLOW_DIALOG_CANCELLATION;
		}

		if is_sheet {
			flags |= TDF_USE_COMMAND_LINKS;
		}

		let state = TaskState {
			window: self,
			request,
		};
		let config = TASKDIALOGCONFIG {
			cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
			hwndParent: self.handle.get(),
			dwFlags: flags,
			pszWindowTitle: PCWSTR(caption.as_ptr()),
			pszMainInstruction: optional(&title),
			pszContent: optional(&message),
			cButtons: buttons.len() as u32,
			pButtons: buttons.as_ptr(),
			nDefaultButton: default_button(&request.buttons)
				.map_or(0, |index| button_id(&request.buttons, index)),
			pfCallback: Some(task_event),
			lpCallbackData: (&raw const state) as isize,
			..Default::default()
		};
		let mut pressed = 0;

		// SAFETY: 渡す文字列、ボタン、state は、表示を閉じて関数が戻るまで有効である。
		let result = unsafe {
			function(
				&config,
				&mut pressed,
				std::ptr::null_mut(),
				std::ptr::null_mut(),
			)
		};

		if result.is_err() || pressed == IDCANCEL.0 {
			return cancel;
		}

		usize::try_from(pressed - FIRST_BUTTON)
			.ok()
			.filter(|index| *index < request.buttons.len())
	}

	/// 指定した位置にメニューを出し、選ばれた項目の番号を返す。
	fn open_menu(&self, request: &DialogRequest) -> Option<usize> {
		let window = self.handle.get();
		let mut point = POINT::default();

		// SAFETY: 作ったメニューはこの中で破棄する。渡す文字列と位置は呼び出しの間有効である。
		unsafe {
			let menu = CreatePopupMenu().ok()?;

			fill_menu(menu, request);

			if let Some([x, y]) = request.at {
				let scale = self.scale();

				point.x = (x * scale).round() as i32;
				point.y = (y * scale).round() as i32;

				let _ = ClientToScreen(window, &mut point);
			} else {
				let _ = GetCursorPos(&mut point);
			}

			self.dialog_opened(Opened::Menu);
			// 前面にしておかないと、外側を押してもメニューが閉じない。
			let _ = SetForegroundWindow(window);
			let chosen = TrackPopupMenu(
				menu,
				TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN,
				point.x,
				point.y,
				None,
				window,
				None,
			);
			let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
			let _ = DestroyMenu(menu);

			usize::try_from(chosen.0).ok()?.checked_sub(1)
		}
	}
}

/// 題名と項目をメニューに加える。番号は、選ばれなかったときの 0 と区別するため 1 から付ける。
///
/// # Safety
///
/// `menu` は、有効なメニューであること。
unsafe fn fill_menu(menu: HMENU, request: &DialogRequest) {
	// SAFETY: 呼び出し条件のとおりで、文字列は OS が写す。
	unsafe {
		if !request.title.is_empty() {
			let title = HSTRING::from(plain_label(&request.title));

			let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &title);
			let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
		}

		for (index, button) in request.buttons.iter().enumerate() {
			let mut flags = MF_STRING;

			if button.disabled {
				flags |= MF_GRAYED;
			}

			if button.checked {
				flags |= MF_CHECKED;
			}

			let label = HSTRING::from(plain_label(&button.label));
			let _ = AppendMenuW(menu, flags, index + 1, &label);
		}
	}
}

/// 開いている表示を閉じさせる。答えは使わない。
fn dismiss(opened: Opened) {
	// SAFETY: 自分が開いた表示に、閉じるよう番号だけを送る。もう閉じていれば何も起きない。
	unsafe {
		match opened {
			Opened::Starting => {}
			Opened::Task(handle) => {
				let _ = PostMessageW(
					Some(handle),
					TDM_CLICK_BUTTON.0 as u32,
					WPARAM(IDCANCEL.0 as usize),
					LPARAM(0),
				);
			}
			Opened::Form(handle) => {
				let _ = PostMessageW(Some(handle), WM_DISMISS, WPARAM(0), LPARAM(0));
			}
			Opened::Common(handle) => {
				let _ = PostMessageW(
					Some(handle),
					WM_COMMAND,
					WPARAM(IDCANCEL.0 as usize),
					LPARAM(0),
				);
			}
			Opened::Menu => {
				let _ = EndMenu();
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 役割だけを決めたボタンを作る。
	fn button(role: DialogRole) -> DialogButton {
		DialogButton {
			label: String::new(),
			role,
			disabled: false,
			checked: false,
			icon: String::new(),
			separator_before: false,
		}
	}

	/// やめるボタンは最後に置き、元に戻せない操作は Enter で選ばない。
	#[test]
	fn orders_buttons() {
		let buttons = [
			button(DialogRole::Cancel),
			button(DialogRole::Destructive),
			button(DialogRole::Normal),
		];

		assert_eq!(order(&buttons), [1, 2, 0]);
		assert_eq!(default_button(&buttons), Some(2));
		assert_eq!(default_button(&buttons[..2]), Some(0));
		assert_eq!(cancel_button(&buttons), Some(0));
		assert_eq!(cancel_button(&buttons[1..]), None);
		assert_eq!(button_id(&buttons, 0), IDCANCEL.0);
		assert_eq!(button_id(&buttons, 2), FIRST_BUTTON + 2);
	}
}
