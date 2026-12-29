//! 通知領域のアイコン、そのメニュー、通知。
//!
//! 通知はアイコンの吹き出しとして出す。Windows 10 と 11 はこれをトースト通知として表示する。

use ruvo_platform::DeviceError;
use serde_json::Value;
use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
	NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
	NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
	AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, MF_SEPARATOR, MF_STRING, PostMessageW,
	SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU,
	WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
};
use windows::core::{HSTRING, PCWSTR};

use super::features::text;
use super::window::{Window, app_icon};

/// アイコンへの操作を知らせるメッセージ。
pub const WM_TRAY: u32 = WM_APP + 4;

/// このウィンドウで使うアイコンの番号。
const ICON: u32 = 1;

/// メニューの項目の上限。
const MAX_ITEMS: usize = 32;

/// アイコンの状態。
#[derive(Default)]
pub struct Tray {
	/// 表示しているか。
	pub(super) added: bool,
	/// アイコンに重ねたときの説明。タスクバーが作り直されたときに使う。
	tooltip: Option<String>,
	/// メニューの項目。`None` は区切り線、値は番号と表示する文字。
	items: Vec<Option<(String, String)>>,
}

/// 固定長の欄に、終わりの印を残して書く。入らない分は文字の区切りで捨てる。
fn fill(target: &mut [u16], value: &str) {
	let mut length = 0;

	for letter in value.chars() {
		if length + letter.len_utf16() >= target.len() {
			break;
		}

		letter.encode_utf16(&mut target[length..]);
		length += letter.len_utf16();
	}

	target[length..].fill(0);
}

/// メニューの項目を読む。
fn read_items(args: &Value) -> Result<Vec<Option<(String, String)>>, DeviceError> {
	let Some(list) = args.get("items") else {
		return Ok(Vec::new());
	};
	let list = list
		.as_array()
		.filter(|list| list.len() <= MAX_ITEMS)
		.ok_or(DeviceError::Invalid)?;

	list.iter()
		.map(|item| {
			if item.as_str() == Some("separator") {
				return Ok(None);
			}

			Ok(Some((
				text(item, "id", 64)?.to_owned(),
				text(item, "title", 128)?.to_owned(),
			)))
		})
		.collect()
}

impl Window {
	/// このアプリのアイコンを指す、空の指定を作る。
	fn icon_data(&self) -> NOTIFYICONDATAW {
		NOTIFYICONDATAW {
			cbSize: size_of::<NOTIFYICONDATAW>() as u32,
			hWnd: self.handle.get(),
			uID: ICON,
			..Default::default()
		}
	}

	/// アイコンを出すか、説明の文を置き換える。
	fn show_icon(&self, tooltip: Option<&str>) -> Result<(), DeviceError> {
		let added = self.tray.borrow().added;
		let mut data = self.icon_data();

		data.uFlags = NIF_MESSAGE | NIF_ICON;
		data.uCallbackMessage = WM_TRAY;
		data.hIcon = app_icon().map_err(|_| DeviceError::Unavailable)?;

		if let Some(tooltip) = tooltip {
			data.uFlags |= NIF_TIP;
			fill(&mut data.szTip, tooltip);
		}

		let message = if added { NIM_MODIFY } else { NIM_ADD };

		// SAFETY: 指定は呼び出しの間有効で、大きさを cbSize で伝えている。
		if !unsafe { Shell_NotifyIconW(message, &data) }.as_bool() {
			return Err(DeviceError::Io);
		}

		let mut tray = self.tray.borrow_mut();

		tray.added = true;

		if let Some(tooltip) = tooltip {
			tray.tooltip = Some(tooltip.to_owned());
		}

		Ok(())
	}

	/// タスクバーが作り直された後に、消えたアイコンを出し直す。
	///
	/// 画面の倍率が変わっただけのときは、アイコンが残っていることもある。
	pub fn restore_tray(&self) {
		if !self.tray.borrow().added {
			return;
		}

		let tooltip = self.tray.borrow().tooltip.clone();

		self.tray.borrow_mut().added = false;

		if self.show_icon(tooltip.as_deref()).is_ok() {
			return;
		}

		// 追加できないのは、同じアイコンが残っているときである。残っていれば更新できる。
		self.tray.borrow_mut().added = true;

		if self.show_icon(tooltip.as_deref()).is_ok() {
			return;
		}

		// 戻す手段のないまま隠れ続けないようにする。
		self.tray.borrow_mut().added = false;

		if self.is_hidden() {
			self.show_window();
		}
	}

	/// `setTray` を実行する。
	pub fn set_tray(&self, args: &Value) -> Result<(), DeviceError> {
		let items = read_items(args)?;
		let tooltip = match args.get("tooltip") {
			Some(_) => Some(text(args, "tooltip", 256)?),
			None => None,
		};

		self.show_icon(tooltip)?;
		self.tray.borrow_mut().items = items;
		Ok(())
	}

	/// アイコンを消す。ないときは何もしない。
	pub fn remove_tray(&self) {
		if !std::mem::take(&mut *self.tray.borrow_mut()).added {
			return;
		}

		let data = self.icon_data();

		// SAFETY: 自分のウィンドウのアイコンだけを消す。
		let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
	}

	/// `showNotification` を実行する。アイコンがなければ出してから知らせる。
	pub fn show_notification(&self, args: &Value) -> Result<(), DeviceError> {
		let title = text(args, "title", 128)?;
		let body = args
			.get("body")
			.and_then(Value::as_str)
			.filter(|body| !body.is_empty() && body.len() <= 1024)
			.ok_or(DeviceError::Invalid)?;

		if !self.tray.borrow().added {
			self.show_icon(None)?;
		}

		let mut data = self.icon_data();

		data.uFlags = NIF_INFO;
		data.dwInfoFlags = NIIF_INFO;
		fill(&mut data.szInfoTitle, title);
		fill(&mut data.szInfo, body);

		// SAFETY: 指定は呼び出しの間有効で、大きさを cbSize で伝えている。
		if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
			Ok(())
		} else {
			Err(DeviceError::Io)
		}
	}

	/// アイコンと通知への操作を処理する。
	pub fn tray_message(&self, lparam: LPARAM) {
		match lparam.0 as u32 {
			WM_LBUTTONUP => {
				// 閉じて隠れているときと最小化したときは、押すとウィンドウが戻る。
				self.show_window();
				self.emit_native("trayClick", &Value::Null);
			}
			WM_RBUTTONUP | WM_CONTEXTMENU => self.tray_menu(),
			NIN_BALLOONUSERCLICK => self.emit_native("notificationClick", &Value::Null),
			_ => {}
		}
	}

	/// メニューを出し、選ばれた項目をアプリに知らせる。
	fn tray_menu(&self) {
		// メニューの表示中もメッセージが届くので、項目を写して借用を終える。
		let items = self.tray.borrow().items.clone();

		if items.is_empty() {
			return;
		}

		// SAFETY: 作ったメニューはこの中で破棄する。渡す文字列は呼び出しの間有効である。
		let chosen = unsafe {
			let Ok(menu) = CreatePopupMenu() else {
				return;
			};

			for (index, item) in items.iter().enumerate() {
				let _ = match item {
					Some((_, title)) => {
						AppendMenuW(menu, MF_STRING, index + 1, &HSTRING::from(title.as_str()))
					}
					None => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
				};
			}

			let mut point = POINT::default();
			let _ = GetCursorPos(&mut point);
			// 前面にしておかないと、外側を押してもメニューが閉じない。
			let _ = SetForegroundWindow(self.handle.get());
			let chosen = TrackPopupMenu(
				menu,
				TPM_RETURNCMD | TPM_RIGHTBUTTON,
				point.x,
				point.y,
				None,
				self.handle.get(),
				None,
			);
			let _ = PostMessageW(Some(self.handle.get()), WM_NULL, WPARAM(0), LPARAM(0));
			let _ = DestroyMenu(menu);

			chosen.0
		};
		let item = usize::try_from(chosen)
			.ok()
			.and_then(|number| number.checked_sub(1))
			.and_then(|index| items.into_iter().nth(index))
			.flatten();

		if let Some((id, _)) = item {
			self.emit_native("tray", &Value::String(id));
		}
	}
}
