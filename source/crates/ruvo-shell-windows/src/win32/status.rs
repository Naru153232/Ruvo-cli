//! 接続と更新の診断を、OS の標準のラベルで表示する。
//!
//! 主な機能
//! - 接続の状況と、最初の画面を出せない理由の表示
//! - 初回表示後のエラーの表示。直前の画面は残す
//!
//! 標準のラベルなので、支援技術からも読める。

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
	CreateWindowExW, DestroyWindow, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
	SetWindowPos, SetWindowTextW, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::common_controls::Font;
use super::window::Window;

/// 説明の左右と上の余白、高さの上限。論理ピクセルで表す。
const MARGIN: f32 = 24.0;
const TOP: f32 = 8.0;
const HEIGHT: f32 = 106.0;

/// `&` を下線の印にせず、そのまま表示する指定（SS_NOPREFIX）。
const PLAIN_TEXT: u32 = 0x80;

/// 表示中のラベルと、その文字の書式。破棄すると画面からも消える。
pub struct Label {
	window: HWND,
	font: Option<Font>,
}

impl Label {
	/// 親の上端にラベルを作る。作れなければ `None`。
	fn new(parent: &Window) -> Option<Self> {
		let style = WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | PLAIN_TEXT);

		// SAFETY: 親は自分のウィンドウで、クラスの名前は OS が用意したものである。
		let window = unsafe {
			CreateWindowExW(
				WINDOW_EX_STYLE::default(),
				w!("STATIC"),
				PCWSTR::null(),
				style,
				0,
				0,
				0,
				0,
				Some(parent.handle.get()),
				None,
				None,
				None,
			)
		}
		.ok()?;
		let mut label = Self { window, font: None };

		label.place(parent);
		Some(label)
	}

	/// 親の大きさと倍率に合わせる。
	fn place(&mut self, parent: &Window) {
		let scale = parent.scale();
		let (width, height) = parent.client_size();
		let physical = |length: f32| (length * scale).round() as i32;

		self.set_font((scale * 96.0).round() as u32);

		// SAFETY: 自分が作ったラベルを動かすだけで、メモリには触れない。
		let _ = unsafe {
			SetWindowPos(
				self.window,
				None,
				physical(MARGIN),
				physical(TOP),
				(width - physical(MARGIN) * 2).max(0),
				physical(HEIGHT).min(height / 5),
				SWP_NOZORDER | SWP_NOACTIVATE,
			)
		};
	}

	/// メッセージの表示に使う、OS の標準の文字にする。
	fn set_font(&mut self, dpi: u32) {
		let Some(font) = Font::message(dpi) else {
			return;
		};

		font.apply(self.window);
		// ラベルが新しい書式に変わった後で、前の書式を解放する。
		self.font = Some(font);
	}
}

impl Drop for Label {
	/// ラベルを画面から消す。
	fn drop(&mut self) {
		// 文字の書式は、この後で解放される。
		// SAFETY: この値だけが所有する。親と一緒に破棄された後なら失敗するだけである。
		let _ = unsafe { DestroyWindow(self.window) };
	}
}

impl Window {
	/// 接続案内は初回のみ表示する。更新成功時には診断を消す。
	pub fn show_status(&self, message: Option<&str>) {
		if message.is_some() && self.shown.get() {
			return;
		}

		self.display_message(message);
	}

	/// 最後の正常な画面を残し、その上端に診断を出す。
	pub fn show_error(&self, message: &str) {
		self.display_message(Some(message));
	}

	/// ウィンドウの大きさに、表示中のラベルを合わせる。
	pub fn place_status(&self) {
		if let Ok(mut status) = self.status.try_borrow_mut()
			&& let Some(label) = status.as_mut()
		{
			label.place(self);
		}
	}

	/// 後から重ねた部品に隠れないよう、案内を一番手前に出す。
	pub fn raise_status(&self) {
		if let Ok(status) = self.status.try_borrow()
			&& let Some(label) = &*status
		{
			// SAFETY: 自分が作ったラベルの重なりの順を変えるだけである。
			let _ = unsafe {
				SetWindowPos(
					label.window,
					Some(HWND_TOP),
					0,
					0,
					0,
					0,
					SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
				)
			};
		}
	}

	/// 表示中の案内を差し替え、成功したらラベルを取り外す。
	fn display_message(&self, message: Option<&str>) {
		self.status_text.replace(message.map(str::to_owned));

		let Some(message) = message else {
			// 破棄すると OS がすぐに呼び返すことがあるので、先に取り出しておく。
			let label = self.status.take();

			drop(label);
			self.shown.set(true);
			self.sync_accessibility();
			return;
		};
		let mut status = self.status.borrow_mut();

		if status.is_none() {
			*status = Label::new(self);
		}

		if let Some(label) = &*status {
			// SAFETY: 自分が作ったラベルに、呼び出しの間有効な文字列を渡す。
			let _ = unsafe { SetWindowTextW(label.window, &HSTRING::from(message)) };
		}

		// 説明は読み上げの木にも入れる。知らせると OS が呼び返すので、借用を終えておく。
		drop(status);
		self.sync_accessibility();
	}
}
