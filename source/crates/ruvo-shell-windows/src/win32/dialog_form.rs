//! 入力欄、暦、時刻の欄を持つダイアログ。
//!
//! タスク ダイアログには入力の部品を置けないので、空のダイアログに標準の部品を並べる。
//! Tab、Enter、Esc の動きは、OS のダイアログの処理に任せる。

use std::cell::{Cell, RefCell};

use ruvo_platform::{DialogAnswer, DialogKind, DialogRequest};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Graphics::Gdi::{
	DRAW_TEXT_FORMAT, DT_CALCRECT, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, DrawTextW, GetDC,
	ReleaseDC, SelectObject,
};
use windows::Win32::UI::Controls::{
	DATETIMEPICK_CLASSW, DTM_GETSYSTEMTIME, DTM_SETFORMATW, DTM_SETSYSTEMTIME, DTS_TIMEFORMAT,
	DTS_UPDOWN, EM_SETCUEBANNER, EM_SETSEL, GDTR_MAX, GDTR_MIN, MCM_GETCURSEL, MCM_GETMINREQRECT,
	MCM_SETCURSEL, MCM_SETRANGE, MONTHCAL_CLASSW,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::common_controls::{Font, plain_label};
use super::dialog::{FIRST_BUTTON, Opened, cancel_button, default_button, order};
use super::moment::{self, MomentKind};
use super::window::{Window, low};

/// 答えずに閉じるよう知らせるメッセージ。
pub const WM_DISMISS: u32 = WM_APP + 8;

/// 端の余白、部品の間、文字の幅、欄とボタンの高さ、ボタンの最小の幅。論理ピクセル。
const MARGIN: f32 = 16.0;
const GAP: f32 = 8.0;
const WIDTH: f32 = 320.0;
const FIELD: f32 = 24.0;
const BUTTON: (f32, f32) = (80.0, 26.0);

/// `&` を下線の印にせず、そのまま表示する指定（SS_NOPREFIX）。
const PLAIN_TEXT: u32 = 0x80;

/// 空のダイアログの設計図。後ろの 3 つの 0 は、メニュー、種類、題名がないことを表す。
#[repr(C)]
struct Template {
	head: DLGTEMPLATE,
	rest: [u16; 3],
}

/// 開いているダイアログ。
struct Form<'a> {
	window: &'a Window,
	request: &'a DialogRequest,
	/// 入力欄か、暦か、時刻の欄。
	field: Cell<HWND>,
	/// 部品の文字の書式。部品より後に解放する。
	font: RefCell<Option<Font>>,
	answer: RefCell<DialogAnswer>,
}

/// ダイアログを開き、閉じるまで待つ。
pub fn open(window: &Window, request: &DialogRequest) -> DialogAnswer {
	let template = Template {
		head: DLGTEMPLATE {
			style: WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | DS_MODALFRAME as u32,
			..Default::default()
		},
		rest: [0; 3],
	};
	let form = Form {
		window,
		request,
		field: Cell::new(HWND::default()),
		font: RefCell::new(None),
		answer: RefCell::new(DialogAnswer {
			button: cancel_button(&request.buttons),
			text: String::new(),
		}),
	};

	// SAFETY: 設計図は DLGTEMPLATE の後に 3 つの空の項目が続く、決められた形である。form は、
	// ダイアログが閉じて関数が戻るまで有効である。
	unsafe {
		DialogBoxIndirectParamW(
			None,
			&template.head,
			Some(window.handle.get()),
			Some(procedure),
			LPARAM((&raw const form) as isize),
		);
	}

	form.answer.take()
}

/// 部品にメッセージを送る。
///
/// # Safety
///
/// `lparam` は、`message` が求める型の、呼び出しの間有効な値を指すこと。
unsafe fn send<T>(part: HWND, message: u32, wparam: usize, lparam: *const T) -> isize {
	// SAFETY: 呼び出し条件のとおりである。
	unsafe {
		SendMessageW(
			part,
			message,
			Some(WPARAM(wparam)),
			Some(LPARAM(lparam as isize)),
		)
		.0
	}
}

/// 上から順に部品を並べる。位置は画素で数える。
struct Layout<'a> {
	dialog: HWND,
	scale: f32,
	font: &'a Font,
	/// 中身の幅。余白は含まない。
	width: i32,
	/// 次の部品を置く高さ。
	top: i32,
}

impl Layout<'_> {
	/// 論理ピクセルを画素にする。
	fn at(&self, length: f32) -> i32 {
		(length * self.scale).round() as i32
	}

	/// 部品を作り、文字の書式を合わせる。
	fn part(
		&self,
		class: PCWSTR,
		text: &str,
		style: u32,
		extended: WINDOW_EX_STYLE,
		[x, y, width, height]: [i32; 4],
		id: i32,
	) -> Option<HWND> {
		// SAFETY: 親は処理中のダイアログで、文字列は呼び出しの間有効である。子ウィンドウの
		// 番号は、メニューの引数に入れて渡す決まりである。
		let part = unsafe {
			CreateWindowExW(
				extended,
				class,
				&HSTRING::from(text),
				WINDOW_STYLE(style | WS_CHILD.0 | WS_VISIBLE.0),
				x,
				y,
				width,
				height,
				Some(self.dialog),
				Some(HMENU(id as isize as *mut _)),
				None,
				None,
			)
		}
		.ok()?;

		self.font.apply(part);
		Some(part)
	}

	/// 文字の大きさを測る。幅が決まっていれば折り返す。
	fn measure(&self, text: &str, width: Option<i32>) -> (i32, i32) {
		let mut units: Vec<u16> = text.encode_utf16().collect();
		let mut rect = RECT {
			right: width.unwrap_or_default(),
			..RECT::default()
		};
		let wrap: DRAW_TEXT_FORMAT = if width.is_some() {
			DT_WORDBREAK
		} else {
			DT_SINGLELINE
		};

		// SAFETY: 借りた描画先は、書式を戻してから返す。書き込み先は有効な RECT である。
		unsafe {
			let context = GetDC(Some(self.dialog));
			let previous = SelectObject(context, self.font.handle().into());

			DrawTextW(
				context,
				&mut units,
				&mut rect,
				DT_CALCRECT | DT_NOPREFIX | wrap,
			);
			SelectObject(context, previous);
			ReleaseDC(Some(self.dialog), context);
		}

		(rect.right, rect.bottom)
	}

	/// 説明の文を置く。空なら何もしない。
	fn text(&mut self, text: &str) {
		if text.is_empty() {
			return;
		}

		let (_, height) = self.measure(text, Some(self.width));
		let area = [self.at(MARGIN), self.top, self.width, height];

		self.part(
			w!("STATIC"),
			text,
			PLAIN_TEXT,
			WINDOW_EX_STYLE::default(),
			area,
			0,
		);
		self.top += height + self.at(GAP);
	}
}

impl Form<'_> {
	/// 部品を並べ、中身に合わせた大きさで親の中央に置く。
	fn build(&self, dialog: HWND) {
		// SAFETY: 親のウィンドウの倍率を読むだけである。
		let dpi = unsafe { GetDpiForWindow(self.window.handle.get()) };
		let scale = self.window.scale();
		let Some(font) = Font::message(dpi) else {
			return;
		};
		let mut layout = Layout {
			dialog,
			scale,
			font: &font,
			width: (WIDTH * scale).round() as i32,
			top: (MARGIN * scale).round() as i32,
		};

		if self.request.kind == DialogKind::Date {
			self.calendar(&mut layout);
		} else {
			layout.text(&self.request.title);
			layout.text(&self.request.message);

			if self.request.kind == DialogKind::Time {
				self.clock(&mut layout);
			} else {
				self.input(&mut layout);
			}
		}

		self.buttons(&mut layout);
		self.fit(&layout, dpi);
		self.font.replace(Some(font));
	}

	/// 1行の入力欄を置く。
	fn input(&self, layout: &mut Layout) {
		let Some(input) = &self.request.input else {
			return;
		};
		let style = if input.secure { ES_PASSWORD } else { 0 } | ES_AUTOHSCROLL;
		let height = layout.at(FIELD);
		let area = [layout.at(MARGIN), layout.top, layout.width, height];
		let made = layout.part(
			w!("EDIT"),
			&input.value,
			style as u32 | WS_TABSTOP.0,
			WS_EX_CLIENTEDGE,
			area,
			0,
		);
		let hint = HSTRING::from(&input.placeholder);

		if let Some(field) = made {
			self.field.set(field);
			// SAFETY: 終わりの印のある文字列を渡す。部品は中身を写す。
			unsafe { send(field, EM_SETCUEBANNER, 1, hint.as_ptr()) };
		}

		layout.top += height + layout.at(GAP);
	}

	/// 月の暦を置く。題名と本文は、暦の幅に合わせて上に置く。
	fn calendar(&self, layout: &mut Layout) {
		let moment = &self.request.moment;
		let time = |seconds| moment::parse(&DialogRequest::moment_text(DialogKind::Date, seconds));
		let made = layout.part(
			MONTHCAL_CLASSW,
			"",
			WS_TABSTOP.0,
			WINDOW_EX_STYLE::default(),
			[0; 4],
			0,
		);
		let Some(field) = made else {
			return;
		};
		let mut size = RECT::default();
		let range = [
			moment.min.and_then(time).unwrap_or_default(),
			moment.max.and_then(time).unwrap_or_default(),
		];
		// 扱えない年までの範囲は、端がないものとして伝える。
		let limits = [(range[0], GDTR_MIN), (range[1], GDTR_MAX)]
			.into_iter()
			.filter(|(time, _)| time.wYear > 0)
			.fold(0, |flags, (_, flag)| flags | flag);

		self.field.set(field);

		// SAFETY: それぞれのメッセージが求める型の、有効な値を渡す。大きさは RECT に書かれる。
		unsafe {
			send(field, MCM_SETRANGE, limits as usize, range.as_ptr());

			if let Some(value) = time(moment.value) {
				send(field, MCM_SETCURSEL, 0, &raw const value);
			}

			send(field, MCM_GETMINREQRECT, 0, &raw mut size);
		}

		layout.width = size.right.max(layout.at(BUTTON.0) * 2 + layout.at(GAP));
		layout.text(&self.request.title);
		layout.text(&self.request.message);

		// SAFETY: 自分が作った部品の位置と大きさだけを変える。
		let _ = unsafe {
			SetWindowPos(
				field,
				None,
				layout.at(MARGIN) + (layout.width - size.right) / 2,
				layout.top,
				size.right,
				size.bottom,
				SWP_NOZORDER | SWP_NOACTIVATE,
			)
		};

		layout.top += size.bottom + layout.at(GAP);
	}

	/// 時と分の欄を置く。
	fn clock(&self, layout: &mut Layout) {
		let height = layout.at(FIELD);
		let area = [layout.at(MARGIN), layout.top, layout.at(100.0), height];
		let made = layout.part(
			DATETIMEPICK_CLASSW,
			"",
			DTS_TIMEFORMAT | DTS_UPDOWN | WS_TABSTOP.0,
			WINDOW_EX_STYLE::default(),
			area,
			0,
		);

		if let Some(field) = made {
			self.field.set(field);

			// SAFETY: 書き方は終わりの印のある静的な文字列で、値は有効な SYSTEMTIME である。
			unsafe {
				send(field, DTM_SETFORMATW, 0, w!("HH':'mm").as_ptr());

				if let Some(value) = moment::parse(&DialogRequest::moment_text(
					DialogKind::Time,
					self.request.moment.value,
				)) {
					send(field, DTM_SETSYSTEMTIME, 0, &raw const value);
				}
			}
		}

		layout.top += height + layout.at(GAP);
	}

	/// ボタンを右端にそろえて置く。最後のボタンが右端になる。
	fn buttons(&self, layout: &mut Layout) {
		let given = &self.request.buttons;
		let main = default_button(given);
		let height = layout.at(BUTTON.1);
		let gap = layout.at(GAP);
		let placed: Vec<(usize, String, i32)> = order(given)
			.into_iter()
			.map(|index| {
				let width = layout.measure(&given[index].label, None).0 + gap * 3;

				(
					index,
					plain_label(&given[index].label),
					width.max(layout.at(BUTTON.0)),
				)
			})
			.collect();
		let total: i32 = placed.iter().map(|(_, _, width)| width + gap).sum::<i32>() - gap;

		layout.width = layout.width.max(total);
		layout.top += gap;

		let mut left = layout.at(MARGIN) + layout.width - total;

		for (index, label, width) in placed {
			let is_main = main == Some(index);
			let style = if is_main {
				BS_DEFPUSHBUTTON
			} else {
				BS_PUSHBUTTON
			};
			let id = FIRST_BUTTON + index as i32;
			let made = layout.part(
				w!("BUTTON"),
				&label,
				style as u32 | WS_TABSTOP.0,
				WINDOW_EX_STYLE::default(),
				[left, layout.top, width, height],
				id,
			);

			// SAFETY: 自分が作ったボタンとダイアログの状態だけを変える。
			unsafe {
				if let Some(made) = made.filter(|_| given[index].disabled) {
					let _ = EnableWindow(made, false);
				}

				if is_main {
					SendMessageW(
						layout.dialog,
						DM_SETDEFID,
						Some(WPARAM(id as usize)),
						Some(LPARAM(0)),
					);
				}
			}

			left += width + gap;
		}

		layout.top += height;
	}

	/// 中身がちょうど入る大きさにして、親のウィンドウの中央に置く。
	fn fit(&self, layout: &Layout, dpi: u32) {
		let margin = layout.at(MARGIN);
		let mut rect = RECT {
			right: layout.width + margin * 2,
			bottom: layout.top + margin,
			..RECT::default()
		};
		let mut parent = RECT::default();
		let title = HSTRING::from(self.window.title.borrow().as_str());

		// SAFETY: 書き込み先は有効な RECT で、変えるのは自分のダイアログだけである。
		unsafe {
			let style = WINDOW_STYLE(GetWindowLongPtrW(layout.dialog, GWL_STYLE) as u32);
			let extended = WINDOW_EX_STYLE(GetWindowLongPtrW(layout.dialog, GWL_EXSTYLE) as u32);
			let _ = AdjustWindowRectExForDpi(&mut rect, style, false, extended, dpi);
			let _ = GetWindowRect(self.window.handle.get(), &mut parent);
			let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);

			let _ = SetWindowTextW(layout.dialog, &title);
			let _ = SetWindowPos(
				layout.dialog,
				None,
				(parent.left + parent.right - width) / 2,
				(parent.top + parent.bottom - height) / 2,
				width,
				height,
				SWP_NOZORDER | SWP_NOACTIVATE,
			);
		}
	}

	/// 入力した文字か、選んだ日付か時刻を読む。
	fn read(&self) -> String {
		let field = self.field.get();
		let mut time = SYSTEMTIME::default();
		let (message, kind) = match self.request.kind {
			DialogKind::Date => (MCM_GETCURSEL, MomentKind::Date),
			DialogKind::Time => (DTM_GETSYSTEMTIME, MomentKind::Time),
			_ => {
				// SAFETY: 書き込み先の長さは、終わりの印を含めてスライスが伝える。
				return unsafe {
					let length = usize::try_from(GetWindowTextLengthW(field)).unwrap_or(0);
					let mut text = vec![0; length + 1];
					let read = usize::try_from(GetWindowTextW(field, &mut text)).unwrap_or(0);

					String::from_utf16_lossy(&text[..read])
				};
			}
		};

		// SAFETY: どちらのメッセージも、有効な SYSTEMTIME に書き込む。
		unsafe { send(field, message, 0, &raw mut time) };
		moment::text(kind, &time)
	}

	/// ボタンか Esc の答えを決める。閉じてよければ `true`。
	fn choose(&self, id: i32) -> bool {
		let buttons = &self.request.buttons;
		let is_escape = id == IDCANCEL.0;
		let button = if is_escape {
			cancel_button(buttons)
		} else {
			usize::try_from(id - FIRST_BUTTON)
				.ok()
				.filter(|index| buttons.get(*index).is_some_and(|button| !button.disabled))
		};

		if button.is_none() && !(is_escape && self.request.cancelable) {
			return false;
		}

		let text = self.read();

		self.answer.replace(DialogAnswer { button, text });
		true
	}
}

/// ダイアログのメッセージを処理する。0 なら OS の標準の処理に任せる。
///
/// # Safety
///
/// OS だけが、[`open`] で開いたダイアログについて呼ぶこと。
unsafe extern "system" fn procedure(
	dialog: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> isize {
	// SAFETY: GWLP_USERDATA には、open が閉じるまで保持する Form だけを入れる。共有参照しか
	// 作らない。
	unsafe {
		if message == WM_INITDIALOG {
			SetWindowLongPtrW(dialog, GWLP_USERDATA, lparam.0);
		}

		let Some(form) = (GetWindowLongPtrW(dialog, GWLP_USERDATA) as *const Form).as_ref() else {
			return 0;
		};

		match message {
			WM_INITDIALOG => {
				form.build(dialog);
				let _ = SetFocus(Some(form.field.get()));
				// 書いてある文字をすぐに置き換えられるよう、すべて選んでおく。
				if form.request.input.is_some() {
					send(form.field.get(), EM_SETSEL, 0, -1isize as *const u8);
				}

				form.window.dialog_opened(Opened::Form(dialog));
				// 入力先は自分で決めた。
				0
			}
			WM_COMMAND => {
				if form.choose(low(wparam.0) as i32) {
					let _ = EndDialog(dialog, 1);
				}

				1
			}
			WM_DISMISS => {
				let _ = EndDialog(dialog, 1);

				1
			}
			_ => 0,
		}
	}
}
