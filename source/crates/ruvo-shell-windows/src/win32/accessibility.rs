//! 共通の読み上げ情報を、UI Automation の支援技術（ナレーターや NVDA など）に渡す。
//!
//! 主な機能
//! - Engine の要素の木を、AccessKit を通して UI Automation の要素として公開する
//! - 支援技術からの押下、値の増減、文字の入力をメインスレッドで Engine に渡す
//!
//! 木の作り方は Linux と共有する ruvo-desktop にある。支援技術がつながっていない間は作らない。

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::Adapter;
use ruvo_desktop::accessibility::{Snapshot, perform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::window::Window;

/// 支援技術から操作が届いたことを知らせるメッセージ。
pub const WM_ACCESSIBILITY: u32 = WM_APP + 2;

/// 支援技術との接続と、最後に渡した内容。
pub struct Accessibility {
	adapter: RefCell<Adapter>,
	last: RefCell<Option<Snapshot>>,
	/// 別のスレッドから届いた操作。メインスレッドで取り出す。
	requests: Arc<Mutex<Vec<ActionRequest>>>,
}

/// 支援技術の操作を受け取り、メインスレッドへ回す。UI Automation のスレッドで呼ばれることがある。
struct Requests {
	queue: Arc<Mutex<Vec<ActionRequest>>>,
	/// ウィンドウの番号。別のスレッドへは数値として渡す。
	window: isize,
}

impl ActionHandler for Requests {
	/// 操作をためて、ウィンドウに知らせる。
	fn do_action(&mut self, request: ActionRequest) {
		if let Ok(mut queue) = self.queue.lock() {
			queue.push(request);
		}

		// SAFETY: 番号だけを使い、内容には触れない。閉じた後なら失敗するだけである。
		let _ = unsafe {
			PostMessageW(
				Some(HWND(self.window as *mut _)),
				WM_ACCESSIBILITY,
				WPARAM(0),
				LPARAM(0),
			)
		};
	}
}

/// 支援技術が初めて問い合わせたときに、木を作る。
struct Activation<'a>(&'a Window);

impl ActivationHandler for Activation<'_> {
	/// Engine を使用中なら作らない。そのときは、次の描画の後に渡す。
	fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
		let snapshot = self.0.snapshot()?;
		let access = self.0.accessibility.get()?;
		let update = snapshot.update(None);

		*access.last.borrow_mut() = Some(snapshot);
		Some(update)
	}
}

impl Accessibility {
	/// 接続を用意する。ウィンドウを表示する前に呼び、WM_GETOBJECT の処理中には呼ばない。
	pub fn new(window: HWND, is_focused: bool) -> Self {
		let requests = Arc::<Mutex<Vec<ActionRequest>>>::default();
		let handler = Requests {
			queue: requests.clone(),
			window: window.0 as isize,
		};

		Self {
			adapter: RefCell::new(Adapter::new(window, is_focused, handler)),
			last: RefCell::default(),
			requests,
		}
	}
}

impl Window {
	/// 今の読み上げ情報を読む。Engine を使用中なら `None`。
	fn snapshot(&self) -> Option<Snapshot> {
		let host = self.host.try_borrow().ok()?;
		let host = host.as_ref()?;
		let status = self.status_text.borrow().clone();

		Some(Snapshot::read(
			host,
			status,
			self.title.borrow().clone(),
			self.scale().into(),
		))
	}

	/// 支援技術の問い合わせに答える。答えないときは標準の処理に任せる。
	pub fn get_object(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
		let access = self.accessibility.get()?;
		// 返した後で UI Automation が呼び返すことがあるので、借用はここで終える。
		let result = {
			let mut adapter = access.adapter.try_borrow_mut().ok()?;

			adapter.handle_wm_getobject(wparam, lparam, &mut Activation(self))?
		};

		Some(result.into())
	}

	/// 描いた後の読み上げ情報を渡す。支援技術がつながっていなければ何もしない。
	pub fn sync_accessibility(&self) {
		let Some(access) = self.accessibility.get() else {
			return;
		};
		let Some(snapshot) = self.snapshot() else {
			return;
		};
		let events = {
			let Ok(mut adapter) = access.adapter.try_borrow_mut() else {
				return;
			};

			adapter.update_if_active(|| {
				let mut last = access.last.borrow_mut();
				let update = snapshot.update(last.as_ref());

				*last = Some(snapshot);
				update
			})
		};

		// 知らせると支援技術が問い合わせてくるので、借用を終えてから送る。
		if let Some(events) = events {
			events.raise();
		}
	}

	/// ウィンドウが入力を受けているかを伝える。
	pub fn accessibility_focus(&self, focused: bool) {
		let Some(access) = self.accessibility.get() else {
			return;
		};
		let events = {
			let Ok(mut adapter) = access.adapter.try_borrow_mut() else {
				return;
			};

			adapter.update_window_focus_state(focused)
		};

		if let Some(events) = events {
			events.raise();
		}
	}

	/// たまった操作を Engine に渡す。
	pub fn perform_accessibility(&self) {
		let Some(access) = self.accessibility.get() else {
			return;
		};
		let requests = match access.requests.lock() {
			Ok(mut queue) => std::mem::take(&mut *queue),
			Err(_) => return,
		};

		for request in &requests {
			self.drive(|host| perform(host, request));
		}
	}
}
