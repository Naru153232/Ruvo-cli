//! キーボードのメッセージを Engine に渡す。
//!
//! 主な機能
//! - 物理キーの受け渡しと、入力欄の編集
//! - 配列とアクセント記号を反映した文字の入力

use ruvo_desktop::editing::edit_commands;
use ruvo_platform::{Event, KeyEvent, Modifiers};
use ruvo_shell_windows::keys;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
	GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
	ToUnicodeEx, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LWIN, VK_MENU, VK_PACKET,
	VK_PROCESSKEY, VK_RCONTROL, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
	MSG, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::window::Window;

/// 文字を調べるときに、入力途中のアクセント記号を変えない指定。
const KEEP_STATE: u32 = 1 << 2;

/// キーが押されているかを返す。
fn is_down(key: VIRTUAL_KEY) -> bool {
	// SAFETY: このスレッドが受け取った入力の状態を読むだけである。
	unsafe { GetKeyState(key.0.into()) < 0 }
}

/// 押されている修飾キーを Engine の形にする。
pub fn modifiers() -> Modifiers {
	// 欧州の配列の AltGr は、左 Ctrl と右 Alt の同時押しとして届く。文字を選ぶキーなので、
	// ショートカットの修飾キーには数えない。
	let is_graph = is_down(VK_LCONTROL) && is_down(VK_RMENU);

	Modifiers {
		shift: is_down(VK_SHIFT),
		ctrl: is_down(VK_CONTROL) && !is_graph,
		alt: is_down(VK_MENU) && !is_graph,
		meta: is_down(VK_LWIN) || is_down(VK_RWIN),
	}
}

/// メッセージから、キーの場所の番号を読む。
fn place(key: u16, lparam: LPARAM) -> u32 {
	let bits = lparam.0 as u32;
	let sent = (bits >> 16) & 0xff;

	// ソフトウェアが送るキーには、場所の番号がないことがある。
	let (scan, is_extended) = if sent == 0 {
		// SAFETY: 番号の対応を調べるだけで、メモリには触れない。
		let found = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) };

		(found & 0xff, found & 0xff00 != 0)
	} else {
		(sent, bits & (1 << 24) != 0)
	};

	if is_extended {
		return scan | keys::EXTENDED;
	}

	scan
}

/// 今の配列で入力される文字を `KeyboardEvent.key` として返す。
fn printed(key: u16, place: u32, modifiers: Modifiers) -> String {
	let mut state = [0u8; 256];
	let mut buffer = [0u16; 8];

	// SAFETY: 書き込み先は、OS が求める大きさの配列である。
	if unsafe { GetKeyboardState(&mut state) }.is_err() {
		return "Unidentified".to_owned();
	}

	// Ctrl や Alt を含めると制御文字になるので、押していないものとして調べる。
	if modifiers.ctrl || modifiers.alt {
		for held in [
			VK_CONTROL,
			VK_LCONTROL,
			VK_RCONTROL,
			VK_MENU,
			VK_LMENU,
			VK_RMENU,
		] {
			state[usize::from(held.0)] = 0;
		}
	}

	// SAFETY: 配列はどちらも呼び出しの間有効で、長さは型とスライスが伝える。
	let count = unsafe {
		let layout = GetKeyboardLayout(0);

		ToUnicodeEx(
			key.into(),
			place & 0xff,
			&state,
			&mut buffer,
			KEEP_STATE,
			Some(layout),
		)
	};

	if count < 0 {
		return "Dead".to_owned();
	}

	let length = (count as usize).min(buffer.len());
	let text = String::from_utf16_lossy(&buffer[..length]);

	if text.is_empty() || text.chars().any(char::is_control) {
		return "Unidentified".to_owned();
	}

	text
}

impl Window {
	/// 取り出したメッセージがキーなら Engine に渡す。使われたら `true` を返し、OS には回さない。
	pub fn filter_key(&self, message: &MSG) -> bool {
		if message.hwnd != self.handle.get() {
			return false;
		}

		let key = message.wParam.0 as u16;
		let is_text = key == VK_PROCESSKEY.0 || key == VK_PACKET.0;

		match message.message {
			// IME が使うキーと、文字だけを送る入力は、後から文字として届く。
			WM_KEYDOWN | WM_SYSKEYDOWN if is_text => false,
			WM_KEYDOWN | WM_SYSKEYDOWN => self.press_key(key, message.lParam),
			WM_KEYUP | WM_SYSKEYUP => {
				let place = place(key, message.lParam);
				let event = self.keyboard.borrow_mut().release(place, modifiers());

				self.send_keys(event);
				false
			}
			_ => false,
		}
	}

	/// 押したキーを、アプリ、文字の編集とコピーの順に渡す。使われたかを返す。
	fn press_key(&self, key: u16, lparam: LPARAM) -> bool {
		let place = place(key, lparam);
		let modifiers = modifiers();
		let name = keys::named(key).map_or_else(|| printed(key, place, modifiers), str::to_owned);
		let is_repeat = lparam.0 as u32 & (1 << 30) != 0;
		let event =
			self.keyboard
				.borrow_mut()
				.press(place, name, keys::code(place), is_repeat, modifiers);
		let sent = event.clone();
		let is_used = self
			.drive(|host| host.engine.handle(Event::Key(sent)))
			.unwrap_or(false);

		is_used || self.edit(&event)
	}

	/// 編集に使うキーなら実行する。使ったかを返す。
	///
	/// 入力欄の外で選んだ文字のコピーにも使う。対象がなければ、Engine が使わなかったと答える。
	fn edit(&self, event: &KeyEvent) -> bool {
		self.drive(|host| {
			let state = host.engine.text_input_state();
			let is_selected = state.is_some_and(|state| !state.selection.is_empty());
			let mut is_used = false;

			for command in edit_commands(event, is_selected) {
				is_used |= host.engine.edit(command);
			}

			is_used
		})
		.unwrap_or(false)
	}

	/// 文字のメッセージなら処理する。違えば `None`。
	pub fn text_message(&self, message: u32, wparam: WPARAM) -> Option<LRESULT> {
		match message {
			WM_CHAR => self.insert_unit(wparam.0 as u16),
			// Alt と文字の組み合わせで警告音を鳴らさない。Alt+Space はウィンドウのメニューを開く。
			WM_SYSCHAR if wparam.0 != usize::from(b' ') => {}
			_ => return None,
		}

		Some(LRESULT(0))
	}

	/// UTF-16 の1単位を受け取り、文字がそろったら入力欄に入れる。
	fn insert_unit(&self, unit: u16) {
		let first = self.surrogate.take();

		if (0xd800..0xdc00).contains(&unit) {
			self.surrogate.set(Some(unit));
			return;
		}

		let units = first.into_iter().chain([unit]);
		let decoded: Result<String, _> = char::decode_utf16(units).collect();
		let Ok(text) = decoded else {
			return;
		};

		// Enter や Backspace も文字として届く。編集は済んでいるので、ここでは使わない。
		if self.input.get().is_some() && !text.chars().any(char::is_control) {
			self.drive(|host| host.engine.replace_text(None, &text));
		}
	}

	/// 押されているキーをすべて離す。
	pub fn release_keys(&self) {
		let keys = self.keyboard.borrow_mut().release_all();

		self.send_keys(keys);
	}

	/// キーのイベントを順に渡す。
	fn send_keys(&self, keys: impl IntoIterator<Item = KeyEvent>) {
		self.drive(|host| {
			for key in keys {
				host.engine.handle(Event::Key(key));
			}
		});
	}
}
