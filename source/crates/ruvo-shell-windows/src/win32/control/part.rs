//! 操作部品の種類ごとの違い。使うコモン コントロール、大きさ、値の読み書き。

use std::cell::{Cell, RefCell};

use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTDATE};
use windows::Win32::UI::Controls::{
	BP_CHECKBOX, BP_RADIOBUTTON, BST_CHECKED, BST_UNCHECKED, CB_SETCUEBANNER, CBS_UNCHECKEDNORMAL,
	CloseThemeData, DATETIMEPICK_CLASSW, DTM_GETSYSTEMTIME, DTM_SETFORMATW, DTM_SETRANGE,
	DTM_SETSYSTEMTIME, DTS_TIMEFORMAT, DTS_UPDOWN, GDTR_MAX, GDTR_MIN, GetThemePartSize,
	MCM_GETCURSEL, MCM_GETMINREQRECT, MCM_SETCURSEL, MCM_SETRANGE, MONTHCAL_CLASSW, PBM_SETMARQUEE,
	PBM_SETPOS, PBM_SETRANGE32, PBS_MARQUEE, PROGRESS_CLASSW, TBM_SETPAGESIZE, TBM_SETPOS,
	TBM_SETRANGEMAX, TBS_BOTH, TBS_NOTICKS, TBS_VERT, TRACKBAR_CLASSW, TS_DRAW, UDM_SETPOS32,
	UDM_SETRANGE32, UDS_HORZ, UPDOWN_CLASSW,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, OpenThemeDataForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::super::common_controls::{self, Font, plain_label};
use super::super::moment::{self, MomentKind};
use super::procedure::return_focus;

/// 割合を整数で渡すときの、全体の値。
const RANGE: i32 = 10_000;

/// 終わりの分からない進行状況が動く間隔 (ミリ秒)。
const MARQUEE: isize = 30;

/// 倍率が 1 のときの DPI。
pub const BASE_DPI: f32 = 96.0;

/// スライダーの位置を聞くメッセージ (TBM_GETPOS)。`windows` クレートに名前がない。
const TBM_GETPOS: u32 = WM_USER;

/// 印の大きさを OS に聞けないときの、辺の長さ。論理ピクセル。
const MARK: f32 = 13.0;

/// 論理ピクセルの、スライダーの太さ、進行状況と計器、ボタン、欄の高さ。
const SLIDER: f32 = 26.0;
const PROGRESS: f32 = 15.0;
const BUTTON: f32 = 28.0;
const FIELD: f32 = 26.0;

/// 増減のボタンの大きさと、日付、時刻、両方の欄の幅。
const STEPPER: (f32, f32) = (52.0, 24.0);
const DATE_WIDTH: f32 = 130.0;
const TIME_WIDTH: f32 = 84.0;
const DATE_TIME_WIDTH: f32 = 180.0;

/// 候補の欄の、文字の上下に OS が足す高さ。論理ピクセル。
const COMBO_FRAME: f32 = 6.0;

/// 日付の書き方を OS に聞けないときの形。
const PLAIN_DATE: &str = "yyyy'-'MM'-'dd";

/// 押した後に、キーボードの入力先をどうするか。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
	/// 離したら、すぐにアプリのウィンドウに返す。
	Press,
	/// 開いた一覧が閉じたら返す。
	Popup,
	/// 文字を入れるので、利用者がほかを押すまで持つ。
	Keep,
}

/// 1つの部品。ウィンドウは、入れ物のウィンドウと一緒に破棄される。
pub struct Part {
	pub kind: ControlKind,
	variant: String,
	pub window: HWND,
	/// 最後に反映した値。
	last: RefCell<Option<Control>>,
	/// スライダーをつかんでいる間か。
	sliding: Cell<bool>,
	/// 文字の書式と、それを作った倍率。
	font: RefCell<Option<(f32, Font)>>,
}

/// 部品にメッセージを送る。
pub fn send(part: HWND, message: u32, wparam: usize, lparam: isize) -> LRESULT {
	// SAFETY: 自分が作った部品に、公開されたメッセージを送る。lparam がポインターのときは、
	// 呼び出し元が、その型の有効な値を渡す。
	unsafe { SendMessageW(part, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }
}

/// このホストが OS の部品で見せる種類と大きさを返す。
///
/// 入り切りのスイッチ、回る輪、つながった選択肢、ページの点、星、円形の計器、離れた日を選べる暦は、
/// コモン コントロールにない。
pub fn supported(window: HWND) -> Vec<ControlSupport> {
	if common_controls::task_dialog().is_none() {
		return Vec::new();
	}

	// SAFETY: 無効なウィンドウなら 0 が返るだけで、メモリには触れない。
	let scale = unsafe { GetDpiForWindow(window) }.max(BASE_DPI as u32) as f32 / BASE_DPI;
	let entry = |kind, variant, (width, height), options| ControlSupport {
		kind,
		variant,
		width,
		height,
		options,
	};
	let mark = |kind| {
		let side = mark_size(window, kind, scale) as f32 / scale;

		entry(kind, "", (side, side), &[])
	};
	let mut list = vec![
		mark(ControlKind::Checkbox),
		mark(ControlKind::Radio),
		entry(ControlKind::Slider, "", (0.0, SLIDER), &[]),
		entry(ControlKind::Slider, "vertical", (SLIDER, 0.0), &[]),
		entry(
			ControlKind::Progress,
			"",
			(0.0, PROGRESS),
			&["indeterminate"],
		),
		entry(ControlKind::Gauge, "", (0.0, PROGRESS), &[]),
		entry(ControlKind::Gauge, "linear", (0.0, PROGRESS), &[]),
		entry(ControlKind::Stepper, "", STEPPER, &[]),
		entry(ControlKind::Select, "", (0.0, FIELD), &[]),
		entry(ControlKind::Combo, "", (0.0, FIELD), &[]),
	];

	for variant in ["", "bordered", "prominent"] {
		list.push(entry(ControlKind::Button, variant, (0.0, BUTTON), &[]));
	}

	for variant in ["compact", "field"] {
		list.push(entry(ControlKind::Date, variant, (DATE_WIDTH, FIELD), &[]));
		list.push(entry(ControlKind::Time, variant, (TIME_WIDTH, FIELD), &[]));
		list.push(entry(
			ControlKind::DateTime,
			variant,
			(DATE_TIME_WIDTH, FIELD),
			&[],
		));
	}

	if let Some((width, height)) = calendar_size(window, scale) {
		let size = (width as f32 / scale, height as f32 / scale);

		list.push(entry(ControlKind::Date, "graphical", size, &[]));
	}

	list
}

/// チェックボックスかラジオボタンの印の、画素の辺の長さを OS に聞く。
fn mark_size(window: HWND, kind: ControlKind, scale: f32) -> i32 {
	let part = if kind == ControlKind::Radio {
		BP_RADIOBUTTON
	} else {
		BP_CHECKBOX
	};
	let dpi = (scale * BASE_DPI).round() as u32;

	// SAFETY: 開いた見た目の情報は、大きさを読んだ後に一度だけ閉じる。
	unsafe {
		let theme = OpenThemeDataForDpi(Some(window), w!("BUTTON"), dpi);

		if theme.is_invalid() {
			return (MARK * scale).round() as i32;
		}

		let size = GetThemePartSize(theme, None, part.0, CBS_UNCHECKEDNORMAL.0, None, TS_DRAW);
		let _ = CloseThemeData(theme);

		size.map_or((MARK * scale).round() as i32, |size| size.cx.max(size.cy))
	}
}

/// 月の暦が 1 か月分を見せるのに要る、画素の幅と高さ。
fn calendar_size(window: HWND, scale: f32) -> Option<(i32, i32)> {
	let control = Control {
		variant: "graphical".to_owned(),
		..Control::new(ControlKind::Date)
	};
	// 大きさを聞くためだけに、隠したまま作る。
	let part = Part::create(window, &control)?;

	part.set_scale(scale);

	let size = part.calendar_size();

	// SAFETY: 上で作った部品を、一度だけ破棄する。
	let _ = unsafe { DestroyWindow(part.window) };

	(size.0 > 0 && size.1 > 0).then_some(size)
}

/// 日付と時刻の欄の書き方。日付は利用者の地域の形にする。
fn field_format(kind: ControlKind) -> Option<String> {
	match kind {
		ControlKind::Time => Some("HH':'mm".to_owned()),
		ControlKind::DateTime => {
			let mut buffer = [0; 80];

			// SAFETY: 書き込み先の長さはスライスが伝える。名前がなければ利用者の地域になる。
			let length =
				unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTDATE, Some(&mut buffer)) };
			// 返される長さは、終わりの印を含む。失敗すると 0 になる。
			let date = usize::try_from(length)
				.ok()
				.and_then(|length| length.checked_sub(1))
				.map(|length| String::from_utf16_lossy(&buffer[..length]))
				.unwrap_or_else(|| PLAIN_DATE.to_owned());

			Some(format!("{date} HH':'mm"))
		}
		_ => None,
	}
}

impl Part {
	/// `parent` の中に作る。コモン コントロールにない種類か、作れなければ `None`。
	pub fn create(parent: HWND, control: &Control) -> Option<Self> {
		let kind = control.kind;
		let variant = control.variant.as_str();
		let (class, style) = match (kind, variant) {
			(ControlKind::Checkbox, "") => (w!("BUTTON"), BS_CHECKBOX as u32),
			(ControlKind::Radio, "") => (w!("BUTTON"), BS_RADIOBUTTON as u32),
			(ControlKind::Button, "prominent") => (w!("BUTTON"), BS_DEFPUSHBUTTON as u32),
			(ControlKind::Button, _) => (w!("BUTTON"), BS_PUSHBUTTON as u32),
			(ControlKind::Slider, "") => (TRACKBAR_CLASSW, TBS_BOTH | TBS_NOTICKS),
			(ControlKind::Slider, "vertical") => {
				(TRACKBAR_CLASSW, TBS_BOTH | TBS_NOTICKS | TBS_VERT)
			}
			(ControlKind::Progress, "") | (ControlKind::Gauge, "" | "linear") => {
				(PROGRESS_CLASSW, 0)
			}
			(ControlKind::Stepper, "") => (UPDOWN_CLASSW, UDS_HORZ),
			(ControlKind::Select, "") => (w!("COMBOBOX"), CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0),
			(ControlKind::Combo, "") => (
				w!("COMBOBOX"),
				(CBS_DROPDOWN | CBS_AUTOHSCROLL) as u32 | WS_VSCROLL.0,
			),
			(ControlKind::Date, "graphical") => (MONTHCAL_CLASSW, 0),
			(ControlKind::Date | ControlKind::DateTime, "compact") => (DATETIMEPICK_CLASSW, 0),
			(ControlKind::Date | ControlKind::DateTime, "field") => {
				(DATETIMEPICK_CLASSW, DTS_UPDOWN)
			}
			(ControlKind::Time, "compact" | "field") => {
				(DATETIMEPICK_CLASSW, DTS_TIMEFORMAT | DTS_UPDOWN)
			}
			_ => return None,
		};
		// SAFETY: 親は同じスレッドが作ったウィンドウで、文字列は静的である。
		let window = unsafe {
			CreateWindowExW(
				WS_EX_NOPARENTNOTIFY,
				class,
				PCWSTR::null(),
				WINDOW_STYLE(style | WS_CHILD.0 | WS_CLIPSIBLINGS.0),
				0,
				0,
				0,
				0,
				Some(parent),
				None,
				None,
				None,
			)
		}
		.ok()?;
		let part = Self {
			kind,
			variant: variant.to_owned(),
			window,
			last: RefCell::new(None),
			sliding: Cell::new(false),
			font: RefCell::new(None),
		};

		part.prepare();
		Some(part)
	}

	/// 値の範囲と書き方を決める。
	fn prepare(&self) {
		let part = self.window;

		match self.kind {
			ControlKind::Slider => {
				send(part, TBM_SETRANGEMAX, 0, RANGE as isize);
				send(part, TBM_SETPAGESIZE, 0, (RANGE / 10) as isize);
			}
			ControlKind::Progress | ControlKind::Gauge => {
				send(part, PBM_SETRANGE32, 0, RANGE as isize);
			}
			ControlKind::Stepper => {
				// 初めの範囲は上下が逆なので、右のボタンで増えるようにする。
				send(part, UDM_SETRANGE32, (-RANGE) as usize, RANGE as isize);
				send(part, UDM_SETPOS32, 0, 0);
			}
			_ => {}
		}

		if let Some(format) = field_format(self.kind) {
			let format = HSTRING::from(format);

			send(part, DTM_SETFORMATW, 0, format.as_ptr() as isize);
		}
	}

	/// 同じ種類と見せ方の部品として使い続けられるか。
	pub fn fits(&self, control: &Control) -> bool {
		self.kind == control.kind && self.variant == control.variant
	}

	/// 月の暦か。
	fn is_calendar(&self) -> bool {
		self.kind == ControlKind::Date && self.variant == "graphical"
	}

	/// 縦に動かすスライダーか。
	fn is_vertical(&self) -> bool {
		self.variant == "vertical"
	}

	/// 暗い配色の見た目の名前。用意のない部品は `None`。
	pub fn dark_theme(&self) -> Option<PCWSTR> {
		match self.kind {
			ControlKind::Checkbox
			| ControlKind::Radio
			| ControlKind::Stepper
			| ControlKind::Button => Some(w!("DarkMode_Explorer")),
			ControlKind::Select => Some(w!("DarkMode_CFD")),
			_ => None,
		}
	}

	/// 押した後の、キーボードの入力先の扱い。
	pub fn focus(&self) -> Focus {
		match self.kind {
			ControlKind::Select => Focus::Popup,
			ControlKind::Combo | ControlKind::Time | ControlKind::DateTime => Focus::Keep,
			ControlKind::Date if !self.is_calendar() => Focus::Keep,
			_ => Focus::Press,
		}
	}

	/// 日付と時刻の部品なら、文字に含まれる項目を返す。
	fn moment(&self) -> Option<MomentKind> {
		match self.kind {
			ControlKind::Date => Some(MomentKind::Date),
			ControlKind::Time => Some(MomentKind::Time),
			ControlKind::DateTime => Some(MomentKind::DateTime),
			_ => None,
		}
	}

	/// 倍率に合う大きさの文字にする。
	pub fn set_scale(&self, scale: f32) {
		let is_same = (self.font.borrow().as_ref()).is_some_and(|(used, _)| *used == scale);

		if is_same {
			return;
		}

		if let Some(font) = Font::message((scale * BASE_DPI).round() as u32) {
			font.apply(self.window);
			// 部品が新しい書式に変わった後で、前の書式を解放する。
			self.font.replace(Some((scale, font)));
		}
	}

	/// 月の暦が 1 か月分を見せるのに要る、画素の幅と高さ。
	fn calendar_size(&self) -> (i32, i32) {
		let mut size = RECT::default();

		send(self.window, MCM_GETMINREQRECT, 0, (&raw mut size) as isize);
		(size.right, size.bottom)
	}

	/// `given` の画素の枠の中での、幅と高さを決める。
	pub fn size(&self, given: (i32, i32), scale: f32) -> (i32, i32) {
		let at = |value: f32| (value * scale).round() as i32;

		match self.kind {
			ControlKind::Checkbox | ControlKind::Radio => {
				let side = mark_size(self.window, self.kind, scale);

				(side, side)
			}
			ControlKind::Stepper => (at(STEPPER.0), at(STEPPER.1)),
			ControlKind::Slider if self.is_vertical() => (at(SLIDER), given.1),
			ControlKind::Slider => (given.0, at(SLIDER)),
			// 大きくすると何か月分も並ぶので、1 か月分にする。
			ControlKind::Date if self.is_calendar() => self.calendar_size(),
			ControlKind::Date
			| ControlKind::Time
			| ControlKind::DateTime
			| ControlKind::Select
			| ControlKind::Combo => (given.0, at(FIELD)),
			_ => given,
		}
	}

	/// 大きさを変えた後に、中の文字の欄の高さを合わせる。
	pub fn resized(&self, scale: f32) {
		if matches!(self.kind, ControlKind::Select | ControlKind::Combo) {
			let height = ((FIELD - COMBO_FRAME) * scale).round() as isize;

			// -1 は、一覧ではなく閉じているときの欄を表す。
			send(self.window, CB_SETITEMHEIGHT, usize::MAX, height);
		}
	}

	/// 使えるか、候補、範囲、値を合わせる。
	///
	/// 利用者が動かした後は部品の値がずれているので、値は前と同じでも確かめる。
	pub fn update(&self, control: &Control) {
		let last = self.last.replace(Some(control.clone()));
		let last = last.as_ref();

		if last.is_none_or(|last| last.disabled != control.disabled) {
			return_focus(self.window);
			// SAFETY: 自分が作った部品の、使えるかどうかだけを変える。
			let _ = unsafe { EnableWindow(self.window, !control.disabled) };
		}

		match self.kind {
			ControlKind::Checkbox | ControlKind::Radio => self.set_checked(control.is_on()),
			ControlKind::Button => {
				if last.is_none_or(|last| last.items.first() != control.items.first()) {
					let label = control.items.first().map_or("", String::as_str);

					self.set_text(&plain_label(label));
				}
			}
			ControlKind::Slider => self.set_position(control.value.unwrap_or_default()),
			ControlKind::Progress | ControlKind::Gauge => self.set_progress(control, last),
			ControlKind::Select | ControlKind::Combo => self.set_choices(control, last),
			ControlKind::Date | ControlKind::Time | ControlKind::DateTime => {
				self.set_moment(control, last);
			}
			_ => {}
		}
	}

	/// 印を付けるか外す。
	fn set_checked(&self, is_on: bool) {
		let state = if is_on { BST_CHECKED } else { BST_UNCHECKED };

		if send(self.window, BM_GETCHECK, 0, 0).0 != state.0 as isize {
			send(self.window, BM_SETCHECK, state.0 as usize, 0);
		}
	}

	/// 部品の文字を変える。
	fn set_text(&self, text: &str) {
		// SAFETY: 自分が作った部品に、呼び出しの間有効な文字列を渡す。
		let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(text)) };
	}

	/// 部品の文字を読む。
	fn text(&self) -> String {
		// SAFETY: 書き込み先の長さは、終わりの印を含めてスライスが伝える。
		unsafe {
			let length = usize::try_from(GetWindowTextLengthW(self.window)).unwrap_or(0);
			let mut text = vec![0; length + 1];
			let read = usize::try_from(GetWindowTextW(self.window, &mut text)).unwrap_or(0);

			String::from_utf16_lossy(&text[..read])
		}
	}

	/// 割合を、部品の整数の位置にする。縦のスライダーは、上の端が大きい値になる。
	fn position(&self, ratio: f32) -> isize {
		let position = (ratio.clamp(0.0, 1.0) * RANGE as f32).round() as isize;

		if self.is_vertical() {
			RANGE as isize - position
		} else {
			position
		}
	}

	/// スライダーを動かす。つかんでいる間は、刻みに丸めた値で引き戻さない。
	fn set_position(&self, ratio: f32) {
		let position = self.position(ratio);

		if !self.sliding.get() && send(self.window, TBM_GETPOS, 0, 0).0 != position {
			send(self.window, TBM_SETPOS, 1, position);
		}
	}

	/// 進行状況と計器の割合を合わせる。
	fn set_progress(&self, control: &Control, last: Option<&Control>) {
		let is_endless = control.value.is_none() && self.kind == ControlKind::Progress;

		if last.is_none_or(|last| last.value.is_none() != control.value.is_none()) {
			self.set_endless(is_endless);
		}

		if !is_endless && last.is_none_or(|last| last.value != control.value) {
			let position = self.position(control.value.unwrap_or_default());

			send(self.window, PBM_SETPOS, position as usize, 0);
		}
	}

	/// 終わりの分からない進行状況の、動く見た目に切り替える。
	fn set_endless(&self, is_endless: bool) {
		// SAFETY: 自分が作った部品の見た目の指定だけを変える。
		unsafe {
			let style = GetWindowLongPtrW(self.window, GWL_STYLE) as u32;
			let style = if is_endless {
				style | PBS_MARQUEE
			} else {
				style & !PBS_MARQUEE
			};

			SetWindowLongPtrW(self.window, GWL_STYLE, style as isize);
		}

		send(
			self.window,
			PBM_SETMARQUEE,
			usize::from(is_endless),
			MARQUEE,
		);
	}

	/// 候補と、選んでいるものか入力した文字を合わせる。
	fn set_choices(&self, control: &Control, last: Option<&Control>) {
		let part = self.window;
		let is_new = last.is_none_or(|last| last.items != control.items);

		if is_new {
			// 入力中の文字は、候補を作り直しても残る。
			send(part, CB_RESETCONTENT, 0, 0);

			for item in &control.items {
				let item = HSTRING::from(item);

				send(part, CB_ADDSTRING, 0, item.as_ptr() as isize);
			}
		}

		if last.is_none_or(|last| last.placeholder != control.placeholder) {
			let hint = HSTRING::from(&control.placeholder);

			send(part, CB_SETCUEBANNER, 0, hint.as_ptr() as isize);
		}

		if self.kind == ControlKind::Combo {
			if self.text() != control.text {
				self.set_text(&control.text);
			}

			return;
		}

		let index = control.value.map_or(-1, |value| value as isize);
		let is_open = send(part, CB_GETDROPPEDSTATE, 0, 0).0 != 0;

		// 一覧を開いている間は、選んでいる途中の行を動かさない。
		if is_new || (!is_open && send(part, CB_GETCURSEL, 0, 0).0 != index) {
			send(part, CB_SETCURSEL, index as usize, 0);
		}
	}

	/// 日付と時刻の範囲と値を合わせる。
	fn set_moment(&self, control: &Control, last: Option<&Control>) {
		let (set_range, set_value) = if self.is_calendar() {
			(MCM_SETRANGE, MCM_SETCURSEL)
		} else {
			(DTM_SETRANGE, DTM_SETSYSTEMTIME)
		};

		if last.is_none_or(|last| last.min != control.min || last.max != control.max) {
			let limits = [moment::parse(&control.min), moment::parse(&control.max)];
			let flags = limits
				.iter()
				.zip([GDTR_MIN, GDTR_MAX])
				.filter(|(limit, _)| limit.is_some())
				.fold(0, |flags, (_, flag)| flags | flag);
			let range = limits.map(Option::unwrap_or_default);

			send(
				self.window,
				set_range,
				flags as usize,
				range.as_ptr() as isize,
			);
		}

		if self.read_moment().as_deref() != Some(&control.text)
			&& let Some(value) = moment::parse(&control.text)
		{
			send(self.window, set_value, 0, (&raw const value) as isize);
		}
	}

	/// 選んでいる日付と時刻を読む。
	fn read_moment(&self) -> Option<String> {
		let kind = self.moment()?;
		let mut time = SYSTEMTIME::default();
		let message = if self.is_calendar() {
			MCM_GETCURSEL
		} else {
			DTM_GETSYSTEMTIME
		};

		send(self.window, message, 0, (&raw mut time) as isize);

		// 刻みがあるときは、前の値から動かした向きに合わせる。
		if kind != MomentKind::Date
			&& let Some(last) = self.last.borrow().as_ref()
			&& let Some(before) = moment::parse(&last.text)
		{
			time.wMinute = moment::snap(before.wMinute, time.wMinute, last.step);
		}

		Some(moment::text(kind, &time))
	}

	/// 部品の今の値がアプリの値と違えば、変化として返す。
	pub fn changed(&self) -> Option<ControlEvent> {
		let last = self.last.borrow();
		let last = last.as_ref()?;

		if self.kind == ControlKind::Select {
			let index = send(self.window, CB_GETCURSEL, 0, 0).0 as f32;

			return (index >= 0.0 && last.value != Some(index))
				.then_some(ControlEvent::Change(index));
		}

		let text = if self.kind == ControlKind::Combo {
			self.text()
		} else {
			self.read_moment()?
		};

		(text != last.text).then_some(ControlEvent::Text(text))
	}

	/// ボタンを押したときの変化。印の付く部品は、反対の状態にするよう頼む。
	pub fn pressed(&self) -> ControlEvent {
		let is_on = self.last.borrow().as_ref().is_some_and(Control::is_on);
		let next = self.kind != ControlKind::Checkbox || !is_on;

		ControlEvent::Change(f32::from(u8::from(next)))
	}

	/// 増減のボタンの変化。押せない側なら `None`。
	pub fn stepped(&self, delta: i32) -> Option<ControlEvent> {
		let last = self.last.borrow();
		let last = last.as_ref()?;
		let is_blocked = delta == 0 || (delta < 0 && last.at_min) || (delta > 0 && last.at_max);

		(!is_blocked).then_some(ControlEvent::Change(delta.signum() as f32))
	}

	/// スライダーが動いたときの変化を、伝える順に返す。
	pub fn slid(&self, is_end: bool) -> impl Iterator<Item = ControlEvent> {
		let position = send(self.window, TBM_GETPOS, 0, 0).0;
		let position = if self.is_vertical() {
			RANGE as isize - position
		} else {
			position
		};
		let start = (!self.sliding.replace(!is_end)).then_some(ControlEvent::Start);
		let change = ControlEvent::Change(position as f32 / RANGE as f32);
		let end = is_end.then_some(ControlEvent::End);

		start.into_iter().chain([change]).chain(end)
	}
}
