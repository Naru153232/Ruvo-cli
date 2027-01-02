//! ウィンドウの作成と、OS から届くメッセージの振り分け。
//!
//! 主な機能
//! - ウィンドウの作成、表示、終了
//! - 大きさ、倍率、前面と背面の切り替わりの通知
//! - 画面の更新に合わせたメッセージの処理
//!
//! イベントの作り方は pointer.rs と keyboard.rs、Engine の依頼の反映は requests.rs に分けている。

use ruvo_platform::msg;
use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use std::time::Duration;

#[cfg(feature = "development")]
use ruvo_desktop::Connection;
use ruvo_desktop::Host;
use ruvo_desktop::keyboard::Keyboard;
use ruvo_desktop::mouse::Buttons;
use ruvo_platform::{Cursor, Event, Lifecycle, TextInput, Viewport};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::accessibility::{Accessibility, WM_ACCESSIBILITY};
use super::control::WM_CONTROL;
use super::dialog::WM_DIALOG;
use super::features::WM_NATIVE;
use super::pointer::Contact;
use super::pressure::WM_MEMORY;
use super::startup::Application;
use super::tray::{Tray, WM_TRAY};

/// 開発サーバーから何か届いたことを知らせるメッセージ。
#[cfg(feature = "development")]
pub const WM_LINK: u32 = WM_APP + 1;

/// 最初のウィンドウの、中身の大きさと最小の大きさ。論理ピクセルで表す。
const SIZE: (i32, i32) = (800, 600);
const MIN_SIZE: (i32, i32) = (200, 150);

/// 倍率が1のときの DPI。
const BASE_DPI: u32 = 96;

/// 画面の更新を待てないときに、代わりに待つ時間。
const FRAME: Duration = Duration::from_millis(16);

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0);

/// ウィンドウと、それに結び付く状態。メインスレッドだけで使う。
pub struct Window {
	pub handle: Cell<HWND>,
	pub host: RefCell<Option<Host>>,
	#[cfg(feature = "development")]
	pub connection: RefCell<Option<Connection>>,
	/// 表示中の画面の画素と、その幅と高さ。
	pub pixels: RefCell<Vec<u8>>,
	pub painted: Cell<(u16, u16)>,
	/// 画素を描いている間に WM_PAINT に答えたので、表示し直す必要があるか。
	pub missed: Cell<bool>,
	/// メモリ不足の監視。
	pub pressure: RefCell<Option<super::pressure::Monitor>>,
	/// 次の画面更新で描くか。
	pub frame: Cell<bool>,
	/// ウィンドウの移動やメニューの表示で、OS がメッセージの処理を受け持っているか。
	pub modal: Cell<bool>,
	pub active: Cell<bool>,
	pub lifecycle: Cell<Lifecycle>,
	/// 最後に Engine へ渡した画面の状態。
	pub viewport: Cell<Option<Viewport>>,
	pub cursor: Cell<Cursor>,
	pub buttons: RefCell<Buttons>,
	/// マウスが外へ出たことの通知を頼んであるか。
	pub tracking: Cell<bool>,
	/// 触れている指とペン。
	pub contacts: RefCell<Vec<Contact>>,
	pub keyboard: RefCell<Keyboard>,
	/// 2つに分けて届く文字の前半。
	pub surrogate: Cell<Option<u16>>,
	/// 編集中の欄。
	pub input: Cell<Option<TextInput>>,
	/// IME で変換している途中か。
	pub composing: Cell<bool>,
	pub status: RefCell<Option<super::status::Label>>,
	/// 表示中の説明の文。読み上げにも使う。
	pub status_text: RefCell<Option<String>>,
	/// ウィンドウの題名。読み上げの木の根の名前になる。
	pub title: RefCell<String>,
	/// 支援技術との接続。ウィンドウを作った後に一度だけ用意する。
	pub accessibility: OnceCell<Accessibility>,
	/// アプリの画面を一度でも表示したか。
	pub shown: Cell<bool>,
	/// まだ実行していない、Windows だけの機能の呼び出し。
	pub native: RefCell<Vec<(u64, ruvo_platform::NativeCall)>>,
	/// 通知領域のアイコン。
	pub tray: RefCell<Tray>,
	/// 画面に重ねている、アプリの UI 部品。
	#[cfg(feature = "native")]
	pub views: RefCell<super::views::Views>,
	/// 画面に重ねている、OS の操作部品。
	pub controls: RefCell<super::control::Controls>,
	/// 開いている OS の表示と、順番を待つ依頼。
	pub dialogs: RefCell<super::dialog::Dialogs>,
	/// 音声と動画の再生。Engine を作るときに用意する。
	#[cfg(feature = "media")]
	pub media: OnceCell<Rc<super::video::Players>>,
	/// タスクバーが作り直されたことを知らせるメッセージの番号。登録できなければ0になる。
	taskbar: u32,
	/// 閉じるボタンで終了せず、通知領域に残るか。
	pub keep_running: Cell<bool>,
	/// 閉じるボタンで隠れているか。
	hidden: Cell<bool>,
}

impl Window {
	/// まだウィンドウのない状態を作る。
	fn new() -> Self {
		Self {
			handle: Cell::new(HWND::default()),
			host: RefCell::new(None),
			#[cfg(feature = "development")]
			connection: RefCell::new(None),
			pixels: RefCell::default(),
			painted: Cell::new((0, 0)),
			missed: Cell::new(false),
			pressure: RefCell::default(),
			frame: Cell::new(false),
			modal: Cell::new(false),
			active: Cell::new(true),
			lifecycle: Cell::new(Lifecycle::Active),
			viewport: Cell::new(None),
			cursor: Cell::new(Cursor::Default),
			buttons: RefCell::default(),
			tracking: Cell::new(false),
			contacts: RefCell::default(),
			keyboard: RefCell::default(),
			surrogate: Cell::new(None),
			input: Cell::new(None),
			composing: Cell::new(false),
			status: RefCell::new(None),
			status_text: RefCell::new(None),
			title: RefCell::default(),
			accessibility: OnceCell::new(),
			shown: Cell::new(false),
			native: RefCell::default(),
			tray: RefCell::default(),
			#[cfg(feature = "native")]
			views: RefCell::default(),
			controls: RefCell::default(),
			dialogs: RefCell::default(),
			#[cfg(feature = "media")]
			media: OnceCell::new(),
			// SAFETY: 終わりの印のある固定の名前を渡すだけで、OS は番号を返す。
			taskbar: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
			keep_running: Cell::new(false),
			hidden: Cell::new(false),
		}
	}

	/// 論理ピクセル1つあたりの物理ピクセル数を返す。
	pub fn scale(&self) -> f32 {
		// SAFETY: 無効なウィンドウなら0が返るだけで、メモリには触れない。
		let dpi = unsafe { GetDpiForWindow(self.handle.get()) };

		dpi.max(BASE_DPI) as f32 / BASE_DPI as f32
	}

	/// 中身の幅と高さを物理ピクセルで返す。
	pub fn client_size(&self) -> (i32, i32) {
		let mut rect = RECT::default();

		// SAFETY: 書き込み先は、呼び出しの間有効な RECT である。失敗したら0のままになる。
		let _ = unsafe { GetClientRect(self.handle.get(), &mut rect) };

		(rect.right, rect.bottom)
	}

	/// 画面の状態が変わっていれば Engine に伝える。
	fn update_viewport(&self) {
		let Some(viewport) = self.read_viewport() else {
			return;
		};

		if self.viewport.replace(Some(viewport)) != Some(viewport) {
			self.drive(|host| host.engine.handle(Event::Viewport(viewport)));
		}
	}

	/// 大きさが変わった。次の画面更新を待つと前の画面が残って見えるので、すぐに描く。
	fn resized(&self) {
		self.place_status();
		self.update_viewport();

		if self.lifecycle.get() != Lifecycle::Background {
			self.draw();
		}
	}

	/// 見えているか、操作できるかを調べて Engine に伝える。
	fn update_lifecycle(&self) {
		// SAFETY: ウィンドウの状態を読むだけで、メモリには触れない。
		let minimized = unsafe { IsIconic(self.handle.get()) }.as_bool();
		let state = if minimized || self.hidden.get() {
			Lifecycle::Background
		} else if self.active.get() {
			Lifecycle::Active
		} else {
			Lifecycle::Inactive
		};

		if self.lifecycle.replace(state) == state {
			return;
		}

		self.drive(|host| {
			host.engine.handle(Event::Lifecycle(state));

			if state == Lifecycle::Background {
				host.release_drawing_buffers();
			}
		});
	}

	/// ウィンドウを隠し、アプリは動かし続ける。
	fn hide_window(&self) {
		self.hidden.set(true);
		// SAFETY: 自分のウィンドウを隠すだけで、メモリには触れない。
		let _ = unsafe { ShowWindow(self.handle.get(), SW_HIDE) };

		self.update_lifecycle();
	}

	/// 隠れているか最小化したウィンドウを戻し、前面に出す。見えていれば何もしない。
	pub fn show_window(&self) {
		// SAFETY: ウィンドウの状態を読むだけで、メモリには触れない。
		let minimized = unsafe { IsIconic(self.handle.get()) }.as_bool();

		if !self.hidden.replace(false) && !minimized {
			return;
		}

		// 最小化したまま隠れたウィンドウは、SW_SHOW では最小化したまま戻る。
		let command = if minimized { SW_RESTORE } else { SW_SHOW };

		// SAFETY: 自分のウィンドウを表示し、前面に出すよう頼むだけである。
		unsafe {
			let _ = ShowWindow(self.handle.get(), command);
			let _ = SetForegroundWindow(self.handle.get());
		}

		self.update_lifecycle();
		self.update_viewport();
	}

	/// 閉じるボタンで隠れているかを返す。
	pub fn is_hidden(&self) -> bool {
		self.hidden.get()
	}

	/// 残る設定に関わらず、アプリを終える。
	pub fn quit(&self) {
		self.keep_running.set(false);
		// SAFETY: 自分のウィンドウに、閉じるよう番号だけを送る。
		let _ = unsafe { PostMessageW(Some(self.handle.get()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
	}

	/// キーボードの入力を受けられるかを Engine に伝える。
	fn focused(&self, focused: bool) {
		if !focused {
			self.release_keys();
		}

		self.drive(|host| host.engine.handle(Event::WindowFocus(focused)));
	}

	/// 倍率の違う画面へ移った。OS が勧める位置と大きさに合わせる。
	///
	/// # Safety
	///
	/// `lparam` は、`WM_DPICHANGED` に付いてきた値であること。
	unsafe fn change_scale(&self, lparam: LPARAM) {
		// SAFETY: 呼び出し条件のとおり、処理の間有効な RECT を指している。
		let rect = unsafe { *(lparam.0 as *const RECT) };

		// SAFETY: 自分のウィンドウの位置を変えるだけで、メモリには触れない。
		let _ = unsafe {
			SetWindowPos(
				self.handle.get(),
				None,
				rect.left,
				rect.top,
				rect.right - rect.left,
				rect.bottom - rect.top,
				SWP_NOZORDER | SWP_NOACTIVATE,
			)
		};

		self.resized();
	}

	/// 利用者が縮められる大きさの下限を伝える。
	///
	/// # Safety
	///
	/// `lparam` は、`WM_GETMINMAXINFO` に付いてきた値であること。
	unsafe fn limit_size(&self, lparam: LPARAM) {
		let (width, height) = self.outer_size(MIN_SIZE);

		// SAFETY: 呼び出し条件のとおり、処理の間だけ書き込める MINMAXINFO を指している。
		let limits = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };

		limits.ptMinTrackSize.x = width;
		limits.ptMinTrackSize.y = height;
	}

	/// 中身を論理ピクセルの大きさにするために必要な、枠を含む物理ピクセルの大きさを返す。
	fn outer_size(&self, (width, height): (i32, i32)) -> (i32, i32) {
		let scale = self.scale();
		let physical = |length: i32| (length as f32 * scale).round() as i32;
		let mut rect = RECT {
			right: physical(width),
			bottom: physical(height),
			..RECT::default()
		};
		let dpi = (scale * BASE_DPI as f32).round() as u32;

		// SAFETY: 書き込み先は、呼び出しの間有効な RECT である。
		let _ = unsafe {
			AdjustWindowRectExForDpi(&mut rect, STYLE, false, WINDOW_EX_STYLE::default(), dpi)
		};

		(rect.right - rect.left, rect.bottom - rect.top)
	}

	/// OS がメッセージの処理を受け持つ間は、描画をタイマーで進める。
	pub fn set_modal(&self, modal: bool) {
		self.modal.set(modal);

		if modal {
			self.start_frame_timer();
		} else {
			self.stop_frame_timer();
		}
	}

	/// メッセージを処理する。`None` なら、OS の標準の処理に任せる。
	///
	/// # Safety
	///
	/// 引数は、このウィンドウに OS が届けたメッセージのものであること。
	unsafe fn message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
		match message {
			WM_PAINT => self.paint(),
			// 描くときに全体を塗るので、先に背景で塗りつぶさない。
			WM_ERASEBKGND => return Some(LRESULT(1)),
			WM_SIZE => {
				self.update_lifecycle();

				if wparam.0 as u32 != SIZE_MINIMIZED {
					self.resized();
				}
			}
			WM_ACTIVATE => {
				self.active.set(low(wparam.0) != WA_INACTIVE);
				self.update_lifecycle();
				self.update_viewport();
				// キーボードの入力先は、標準の処理が決める。
				return None;
			}
			// 操作部品が一時的に受け取るだけなので、入力先は動いていないものとして扱う。
			WM_SETFOCUS | WM_KILLFOCUS if self.borrows_focus(HWND(wparam.0 as *mut _)) => {
				self.commit_composing();
			}
			WM_SETFOCUS => {
				self.focused(true);
				self.accessibility_focus(true);
			}
			WM_KILLFOCUS => {
				self.focused(false);
				self.accessibility_focus(false);
			}
			// 答えないときは、標準の処理に任せる。
			WM_GETOBJECT => return self.get_object(wparam, lparam),
			WM_ACCESSIBILITY => self.perform_accessibility(),
			WM_NATIVE => self.perform_native(),
			WM_MEMORY => {
				self.drive(Host::release_memory);
			}
			WM_CONTROL => self.perform_controls(),
			WM_DIALOG => self.perform_dialogs(),
			#[cfg(feature = "media")]
			super::video_notify::WM_MEDIA => self.receive_media(),
			WM_TRAY => self.tray_message(lparam),
			_ if self.taskbar != 0 && message == self.taskbar => self.restore_tray(),
			WM_DWMCOLORIZATIONCOLORCHANGED => {
				self.accent_changed();
				return None;
			}
			// SAFETY: 引数は、このメッセージのものである。
			WM_DPICHANGED => unsafe { self.change_scale(lparam) },
			// SAFETY: 引数は、このメッセージのものである。
			WM_GETMINMAXINFO => unsafe { self.limit_size(lparam) },
			WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
				self.update_viewport();
				return None;
			}
			WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => self.set_modal(true),
			WM_EXITSIZEMOVE | WM_EXITMENULOOP => self.set_modal(false),
			WM_TIMER => self.timer(wparam.0),
			// Alt だけを押したときに、見えないメニューへ入力先が移るのを防ぐ。Alt+Space は残す。
			WM_SYSCOMMAND if wparam.0 as u32 & 0xfff0 == SC_KEYMENU && lparam.0 == 0 => {}
			#[cfg(feature = "development")]
			WM_LINK => self.receive_events(),
			WM_CLOSE if self.keep_running.get() && self.tray.borrow().added => self.hide_window(),
			WM_ENDSESSION if wparam.0 != 0 => self.shut_down(),
			WM_DESTROY => {
				self.remove_tray();
				self.shut_down();
				// SAFETY: メインスレッドのメッセージの処理を終わらせる。
				unsafe { PostQuitMessage(0) };
			}
			_ => {
				return self
					.pointer_message(message, wparam, lparam)
					.or_else(|| self.ime_message(message, wparam, lparam))
					.or_else(|| self.text_message(message, wparam));
			}
		}

		Some(LRESULT(0))
	}
}

/// 下位16ビットを返す。
pub fn low(value: usize) -> u32 {
	value as u32 & 0xffff
}

/// 上位16ビットを返す。
pub fn high(value: usize) -> u32 {
	(value as u32) >> 16
}

/// ウィンドウを開き、閉じられるまでメッセージを処理する。
pub fn open() -> Result<(), String> {
	let application = Application::read()?;
	// ウィンドウが破棄されるまで動かさず、解放もしない。処理が終わるまでこの関数が所有する。
	let window = Rc::new(Window::new());
	let created = create(&window, application.name());

	created.map_err(|error| msg!("window.create", error))?;
	window.title.replace(application.name().to_owned());
	// UI Automation は、最初の問い合わせより前に用意しておく必要がある。
	let _ = window
		.accessibility
		.set(Accessibility::new(window.handle.get(), false));

	window.start(&application);

	// SAFETY: 上で作ったウィンドウを表示し、前面に出すよう頼む。
	unsafe {
		let _ = ShowWindow(window.handle.get(), SW_SHOWNORMAL);
		let _ = SetForegroundWindow(window.handle.get());
	}

	process_messages(&window);
	Ok(())
}

/// 配布版の実行ファイルに書いたアイコン (番号 1)。なければ OS の標準のもの。
pub(super) fn app_icon() -> windows::core::Result<HICON> {
	// SAFETY: 番号はポインターに見せて渡す決まりで、参照はされない。読んだアイコンは解放しない。
	unsafe {
		let instance = GetModuleHandleW(None)?.into();

		LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1)))
			.or_else(|_| LoadIconW(None, IDI_APPLICATION))
	}
}

/// ウィンドウを作り、画面の倍率に合わせた大きさにする。
fn create(window: &Rc<Window>, title: &str) -> windows::core::Result<()> {
	let class = w!("RuvoWindow");

	// SAFETY: 登録する値と文字列は呼び出しの間有効である。作成時に渡す Window は Rc が所有し、
	// WM_NCDESTROY で参照を外すまで open が保持する。
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let description = WNDCLASSEXW {
			cbSize: size_of::<WNDCLASSEXW>() as u32,
			lpfnWndProc: Some(procedure),
			hInstance: instance,
			hIcon: app_icon()?,
			hCursor: LoadCursorW(None, IDC_ARROW)?,
			lpszClassName: class,
			..Default::default()
		};

		if RegisterClassExW(&description) == 0 {
			return Err(windows::core::Error::from_thread());
		}

		let handle = CreateWindowExW(
			WINDOW_EX_STYLE::default(),
			class,
			&HSTRING::from(title),
			STYLE,
			CW_USEDEFAULT,
			CW_USEDEFAULT,
			SIZE.0,
			SIZE.1,
			None,
			None,
			Some(instance),
			Some(Rc::as_ptr(window).cast::<c_void>()),
		)?;
		let (width, height) = window.outer_size(SIZE);

		SetWindowPos(
			handle,
			None,
			0,
			0,
			width,
			height,
			SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
		)
	}
}

/// メッセージを処理し、画面の更新に合わせて描く。ウィンドウが閉じると戻る。
fn process_messages(window: &Window) {
	let mut message = MSG::default();

	loop {
		// SAFETY: 書き込み先は有効な MSG である。取り出した内容は変えずに OS へ渡す。
		unsafe {
			while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
				if message.message == WM_QUIT {
					return;
				}

				// アプリや入力欄が使ったキーは、文字の入力やメニューの操作に回さない。
				if window.filter_key(&message) {
					continue;
				}

				let _ = TranslateMessage(&message);

				DispatchMessageW(&message);
			}
		}

		if window.frame.get() {
			// SAFETY: 引数はなく、次の画面更新まで待つだけである。
			if unsafe { DwmFlush() }.is_err() {
				std::thread::sleep(FRAME);
			}

			window.draw();
			continue;
		}

		// SAFETY: 引数はなく、次のメッセージまで待つだけである。
		let _ = unsafe { WaitMessage() };
	}
}

/// OS から呼ばれる窓口。作成時に渡した [`Window`] を見つけて処理を任せる。
///
/// # Safety
///
/// OS だけが、登録したクラスのウィンドウについて、作成したスレッドで呼ぶこと。
unsafe extern "system" fn procedure(
	handle: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> LRESULT {
	// SAFETY: GWLP_USERDATA には null か、create が渡した Window だけを入れる。Window は
	// WM_NCDESTROY で外すまで open が所有し、共有参照しか作らない。
	unsafe {
		if message == WM_NCCREATE {
			let creation = &*(lparam.0 as *const CREATESTRUCTW);

			SetWindowLongPtrW(handle, GWLP_USERDATA, creation.lpCreateParams as isize);
		}

		let window = GetWindowLongPtrW(handle, GWLP_USERDATA) as *const Window;

		if window.is_null() {
			return DefWindowProcW(handle, message, wparam, lparam);
		}

		let window = &*window;

		window.handle.set(handle);

		if message == WM_NCDESTROY {
			SetWindowLongPtrW(handle, GWLP_USERDATA, 0);
			return DefWindowProcW(handle, message, wparam, lparam);
		}

		window
			.message(message, wparam, lparam)
			.unwrap_or_else(|| DefWindowProcW(handle, message, wparam, lparam))
	}
}
