//! チェックボックスや日付の欄などを、コモン コントロールで表示する。
//!
//! 部品ごとに、見える範囲で切り抜く子ウィンドウを置き、その中に部品を置く。値はアプリが持ち、
//! 部品の操作は Engine に知らせるだけにする。次の一覧で届いた値に、部品を合わせ直す。
//!
//! キーボードの入力先は、文字を入れる部品を除いて、いつもアプリのウィンドウにある。

mod part;
mod procedure;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub use part::supported;
use part::{Focus, Part};
use ruvo_platform::{ColorScheme, Control, ControlEvent, ControlKind, NodeId, Overlay};
use ruvo_platform::{OverlayContent, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
	CreateCompatibleBitmap, CreateCompatibleDC, CreatePatternBrush, DeleteDC, DeleteObject, HBRUSH,
	HDC, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, SelectObject,
	SetBkMode, SetBrushOrgEx, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
	DTN_DATETIMECHANGE, MCN_SELECT, NMHDR, NMUPDOWN, SetWindowTheme, TB_ENDTRACK, UDN_DELTAPOS,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use super::window::{Window, high, low};

/// 部品の操作を Engine に渡すよう、自分に知らせるメッセージ。
pub const WM_CONTROL: u32 = WM_APP + 6;

/// 表示している部品。破棄すると画面からも消える。
struct Shown {
	/// 見える範囲のウィンドウ。
	clip: HWND,
	part: Part,
	/// 要素の枠と見える範囲。
	overlay: RefCell<Overlay>,
	placed: Cell<Option<Placed>>,
	/// 最後に描いたときの、背景の画素の指紋。
	background: Cell<Option<u64>>,
	/// 背景を部品に塗らせるための筆。
	brush: Cell<Option<HBRUSH>>,
	/// 入力欄の編集を始めたと、Engine に伝えてあるか。
	is_typing: Cell<bool>,
}

/// 画素で表した置き場所と、部品の見た目を決める設定。
#[derive(Clone, Copy, PartialEq)]
struct Placed {
	/// 見える範囲。左、上、幅、高さ。
	clip: [i32; 4],
	/// 部品の位置。見える範囲の左上から数える。
	part: [i32; 4],
	visible: bool,
	is_dark: bool,
	scale: f32,
}

/// 部品の処理が終わった後で、Engine に渡すもの。
enum Pending {
	Event(ControlEvent),
	/// 部品の値を読み、変わっていれば渡す。知らせの途中では、値がまだ古いことがある。
	Read,
	/// 入力先が動いた。中の欄への受け渡しで何度も届くので、渡すときに今の状態を調べる。
	Focus,
}

/// 要素ごとの部品と、まだ Engine に渡していない操作。
#[derive(Default)]
pub struct Controls {
	/// OS が作業の途中で呼び返しても使えるように、借りずに写して使う。
	shown: HashMap<NodeId, Rc<Shown>>,
	pending: Vec<(NodeId, Pending)>,
}

/// 論理ピクセルの四角形を画素にする。隣の要素との間に隙間ができないよう、両端を丸める。
fn pixels(rect: Rect, scale: f32) -> [i32; 4] {
	let at = |value: f32| (value * scale).round() as i32;
	let (left, top) = (at(rect.x), at(rect.y));

	[
		left,
		top,
		at(rect.x + rect.width) - left,
		at(rect.y + rect.height) - top,
	]
}

impl Shown {
	/// 隠れた部品を作る。コモン コントロールにない種類か、作れなければ `None`。
	fn create(parent: HWND, control: &Control, overlay: &Overlay) -> Option<Self> {
		if !procedure::register() {
			return None;
		}

		// SAFETY: 親は同じスレッドが作ったウィンドウで、文字列は静的である。
		let clip = unsafe {
			CreateWindowExW(
				WS_EX_NOPARENTNOTIFY,
				procedure::CLASS,
				PCWSTR::null(),
				WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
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
		let Some(part) = Part::create(clip, control) else {
			// SAFETY: 上で作ったウィンドウを、一度だけ破棄する。
			let _ = unsafe { DestroyWindow(clip) };

			return None;
		};

		procedure::intercept(part.window);
		Some(Self {
			clip,
			part,
			overlay: RefCell::new(overlay.clone()),
			placed: Cell::new(None),
			background: Cell::new(None),
			brush: Cell::new(None),
			is_typing: Cell::new(false),
		})
	}

	/// 要素の枠の中での、部品の位置と大きさを決める。大きさの決まった部品は中央に置く。
	fn layout(&self, scale: f32, is_dark: bool) -> Placed {
		let overlay = self.overlay.borrow();
		let clip = pixels(overlay.clip, scale);
		let frame = pixels(overlay.frame, scale);
		let (width, height) = self.part.size((frame[2], frame[3]), scale);

		Placed {
			clip,
			part: [
				frame[0] - clip[0] + (frame[2] - width) / 2,
				frame[1] - clip[1] + (frame[3] - height) / 2,
				width,
				height,
			],
			visible: overlay.visible && clip[2] > 0 && clip[3] > 0,
			is_dark,
			scale,
		}
	}

	/// 位置か配色が変わっていれば反映する。
	fn place(&self, scale: f32, is_dark: bool) {
		self.part.set_scale(scale);

		let next = self.layout(scale, is_dark);
		let previous = self.placed.replace(Some(next));

		if previous == Some(next) {
			return;
		}

		// 動かすと背景も変わるので、次の描画で描き直させる。
		self.background.set(None);

		if previous.is_none_or(|previous| previous.is_dark != is_dark) {
			self.set_theme(is_dark);
		}

		let is_resized = previous.is_none_or(|previous| {
			previous.part[2..] != next.part[2..] || previous.scale != next.scale
		});
		let flags = SWP_NOACTIVATE | SWP_NOZORDER;
		let visibility = if next.visible {
			SWP_SHOWWINDOW
		} else {
			procedure::return_focus(self.part.window);
			SWP_HIDEWINDOW
		};
		let [left, top, width, height] = next.part;
		let clip = next.clip;

		// SAFETY: 自分が作ったウィンドウの位置と表示だけを変える。
		unsafe {
			let _ = SetWindowPos(
				self.part.window,
				None,
				left,
				top,
				width,
				height,
				flags | SWP_SHOWWINDOW,
			);
			let _ = SetWindowPos(
				self.clip,
				None,
				clip[0],
				clip[1],
				clip[2],
				clip[3],
				flags | visibility | SWP_NOCOPYBITS,
			);
		}

		if is_resized {
			self.part.resized(scale);
		}
	}

	/// 暗い配色では、エクスプローラーと同じ暗い見た目にする。用意のない部品は変わらない。
	fn set_theme(&self, is_dark: bool) {
		let Some(dark) = self.part.dark_theme() else {
			return;
		};
		let name = if is_dark { dark } else { PCWSTR::null() };

		// SAFETY: 自分が作った部品に、静的な名前を渡すだけである。
		let _ = unsafe { SetWindowTheme(self.part.window, name, PCWSTR::null()) };
	}

	/// 下の画面が変わっていれば、部品の背景を描き直す。
	fn refresh(&self, window: &Window) {
		let Some(placed) = self.placed.get().filter(|placed| placed.visible) else {
			return;
		};
		let background = Some(window.area_hash(placed.clip));

		if self.background.replace(background) == background {
			return;
		}

		// SAFETY: 自分が作ったウィンドウを、中の部品も含めて描き直させるだけである。
		let _ = unsafe {
			RedrawWindow(
				Some(self.clip),
				None,
				None,
				RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
			)
		};
	}

	/// 部品の後ろの画面を模様にした筆を作り、部品の描画先に合わせる。
	fn background_brush(&self, window: &Window, context: HDC) -> Option<HBRUSH> {
		let placed = self.placed.get()?;
		let [left, top, width, height] = placed.part;
		let area = [placed.clip[0] + left, placed.clip[1] + top, width, height];

		// SAFETY: 作った描画先と画像は、筆に写した後に解放する。筆は、次に作り直すか部品を
		// 破棄するまで、この値が所有する。
		let brush = unsafe {
			let memory = CreateCompatibleDC(Some(context));
			let bitmap = CreateCompatibleBitmap(context, width.max(1), height.max(1));
			let previous = SelectObject(memory, bitmap.into());

			window.paint_area(memory, area);
			SelectObject(memory, previous);

			let brush = CreatePatternBrush(bitmap);
			let _ = DeleteObject(bitmap.into());
			let _ = DeleteDC(memory);
			let _ = SetBrushOrgEx(context, 0, 0, None);

			SetBkMode(context, TRANSPARENT);
			brush
		};

		self.keep_brush((!brush.is_invalid()).then_some(brush));
		self.brush.get()
	}

	/// 筆を差し替え、前のものを解放する。
	fn keep_brush(&self, brush: Option<HBRUSH>) {
		if let Some(old) = self.brush.replace(brush) {
			// SAFETY: この値だけが所有し、部品は描くたびに新しい筆を受け取る。
			let _ = unsafe { DeleteObject(old.into()) };
		}
	}
}

impl Drop for Shown {
	/// 部品も一緒に破棄される。
	fn drop(&mut self) {
		procedure::return_focus(self.part.window);

		// SAFETY: 作ったスレッドで一度だけ破棄する。親が先に破棄していれば、失敗するだけである。
		let _ = unsafe { DestroyWindow(self.clip) };

		self.keep_brush(None);
	}
}

impl Window {
	/// 一覧に合わせて部品を作り、動かし、外す。Engine を借りていないときに呼ぶ。
	pub fn apply_controls(&self, overlays: &[Overlay]) {
		let mut old = std::mem::take(&mut self.controls.borrow_mut().shown);
		let mut next = HashMap::new();
		let mut is_new = false;

		for overlay in overlays {
			let OverlayContent::Control(control) = &overlay.content else {
				continue;
			};
			let found = old
				.remove(&overlay.node)
				.filter(|shown| shown.part.fits(control))
				.or_else(|| {
					is_new = true;
					Shown::create(self.handle.get(), control, overlay).map(Rc::new)
				});
			let Some(shown) = found else {
				continue;
			};

			shown.part.update(control);
			shown.overlay.replace(overlay.clone());
			next.insert(overlay.node, shown);
		}

		// 残ったものは、ここで破棄して外す。
		drop(old);
		self.controls.borrow_mut().shown = next;
		self.place_controls();

		if is_new {
			self.raise_status();
		}
	}

	/// 今ある部品を写して返す。
	fn shown_controls(&self) -> Vec<Rc<Shown>> {
		self.controls.borrow().shown.values().cloned().collect()
	}

	/// 部品の位置、大きさ、配色を、今の倍率と設定に合わせる。
	fn place_controls(&self) {
		let scale = self.scale();
		let is_dark = self
			.viewport
			.get()
			.is_some_and(|viewport| viewport.color_scheme == ColorScheme::Dark);

		for shown in self.shown_controls() {
			shown.place(scale, is_dark);
		}
	}

	/// 画面を描いた後に、部品の位置と背景を合わせる。
	pub fn refresh_controls(&self) {
		self.place_controls();

		for shown in self.shown_controls() {
			shown.refresh(self);
		}
	}

	/// 切り抜くウィンドウから、要素と部品を探す。
	fn find_control(&self, clip: HWND) -> Option<(NodeId, Rc<Shown>)> {
		self.controls
			.borrow()
			.shown
			.iter()
			.find(|(_, shown)| shown.clip == clip)
			.map(|(node, shown)| (*node, shown.clone()))
	}

	/// 切り抜くウィンドウの中の部品の、入力先の扱いを返す。
	fn control_focus(&self, clip: HWND) -> Option<Focus> {
		self.find_control(clip).map(|(_, shown)| shown.part.focus())
	}

	/// 押されている間だけ、入力先をアプリのウィンドウから借りる部品かを返す。
	pub fn borrows_focus(&self, window: HWND) -> bool {
		procedure::clip_of(window)
			.and_then(|clip| self.control_focus(clip))
			.is_some_and(|focus| focus != Focus::Keep)
	}

	/// 操作をためて、部品の処理が終わった後で渡すよう自分に知らせる。
	///
	/// すぐに渡すと、アプリの応答で、メッセージを処理している部品を破棄することがある。
	fn queue_control(&self, node: NodeId, pending: impl IntoIterator<Item = Pending>) {
		self.controls
			.borrow_mut()
			.pending
			.extend(pending.into_iter().map(|item| (node, item)));

		// SAFETY: 自分のウィンドウに番号だけを送る。
		let _ = unsafe { PostMessageW(Some(self.handle.get()), WM_CONTROL, WPARAM(0), LPARAM(0)) };
	}

	/// 入力欄で決定のキーを押したことを伝える。
	fn submit_control(&self, clip: HWND) {
		if let Some((node, _)) = self.find_control(clip) {
			self.queue_control(node, [Pending::Read, Pending::Event(ControlEvent::End)]);
		}
	}

	/// 入力欄が、キーボードの入力先になったか、入力先でなくなったことを伝える。
	fn control_focus_moved(&self, clip: HWND) {
		if let Some((node, _)) = self.find_control(clip) {
			self.queue_control(node, [Pending::Focus]);
		}
	}

	/// 今の入力先に合わせて、編集の始まりか終わりを Engine に伝える。変わっていなければ何もしない。
	fn sync_typing(&self, node: NodeId) {
		let shown = self.controls.borrow().shown.get(&node).cloned();
		let Some(shown) = shown else {
			return;
		};
		let is_typing = procedure::has_focus(shown.part.window);

		if shown.is_typing.replace(is_typing) != is_typing {
			self.drive(|host| host.engine.control_focus(node, is_typing));
		}
	}

	/// Ruvo の入力欄が編集を始めたとき、編集中の部品から入力先を取り戻す。
	///
	/// 部品の編集を Engine に伝える前は、前の欄の状態が届いただけなので、奪わない。
	pub fn leave_control(&self) {
		for shown in self.shown_controls() {
			if shown.is_typing.get() {
				procedure::return_focus(shown.part.window);
			}
		}
	}

	/// 部品が親に知らせるメッセージを処理する。`None` なら OS の標準の処理に任せる。
	///
	/// # Safety
	///
	/// 引数は、`clip` のウィンドウに OS か部品が届けたメッセージのものであること。
	unsafe fn control_message(
		&self,
		clip: HWND,
		message: u32,
		wparam: WPARAM,
		lparam: LPARAM,
	) -> Option<LRESULT> {
		let (node, shown) = self.find_control(clip)?;
		let part = &shown.part;
		let context = HDC(wparam.0 as *mut _);

		match message {
			WM_ERASEBKGND | WM_PRINTCLIENT => {
				self.paint_area(context, shown.placed.get()?.clip);
				Some(LRESULT(1))
			}
			WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
				let brush = shown.background_brush(self, context)?;

				Some(LRESULT(brush.0 as isize))
			}
			WM_COMMAND => {
				match (part.kind, high(wparam.0)) {
					(ControlKind::Select | ControlKind::Combo, code) => {
						if code == CBN_CLOSEUP && part.focus() == Focus::Popup {
							procedure::return_focus(part.window);
						}

						if matches!(code, CBN_CLOSEUP | CBN_SELCHANGE | CBN_EDITCHANGE) {
							self.queue_control(node, [Pending::Read]);
						}
					}
					(_, BN_CLICKED) => self.queue_control(node, [Pending::Event(part.pressed())]),
					_ => return None,
				}

				Some(LRESULT(0))
			}
			WM_HSCROLL | WM_VSCROLL if part.kind == ControlKind::Slider => {
				let events = part.slid(low(wparam.0) == TB_ENDTRACK);

				self.queue_control(node, events.map(Pending::Event));
				Some(LRESULT(0))
			}
			WM_NOTIFY => {
				let header = lparam.0 as *const NMHDR;

				// SAFETY: WM_NOTIFY の lparam は NMHDR で始まる値を指し、UDN_DELTAPOS では
				// NMUPDOWN になる。どちらも処理の間だけ読む。
				match unsafe { (*header).code } {
					UDN_DELTAPOS => {
						// SAFETY: 上のとおりである。
						let delta = unsafe { (*header.cast::<NMUPDOWN>()).iDelta };

						self.queue_control(node, part.stepped(delta).map(Pending::Event));
						// 押した向きだけを知らせるので、部品の値は動かさない。
						Some(LRESULT(1))
					}
					DTN_DATETIMECHANGE | MCN_SELECT => {
						self.queue_control(node, [Pending::Read]);
						Some(LRESULT(0))
					}
					_ => None,
				}
			}
			_ => None,
		}
	}

	/// Engine に操作を渡す。部品の処理が終わった後の、次の番に呼ばれる。
	pub fn perform_controls(&self) {
		let pending = std::mem::take(&mut self.controls.borrow_mut().pending);

		for (node, item) in pending {
			let event = match item {
				Pending::Event(event) => Some(event),
				Pending::Read => {
					let shown = self.controls.borrow().shown.get(&node).cloned();

					shown.and_then(|shown| shown.part.changed())
				}
				Pending::Focus => {
					self.sync_typing(node);
					None
				}
			};

			if let Some(event) = event {
				self.drive(|host| host.engine.control_event(node, event));
			}
		}
	}
}
