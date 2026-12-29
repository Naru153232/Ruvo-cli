//! 共通の読み上げ情報を、AT-SPI の支援技術（Orca など）に渡す。
//!
//! 主な機能
//! - Engine の要素を AccessKit の木に直す
//! - 支援技術からの押下、値の増減、文字の入力を Engine に渡す
//!
//! 支援技術がつながっていない間は、読み上げ情報を作らない。

use accesskit::ActionRequest;
use accesskit_winit::{Adapter, WindowEvent as Request};
use ruvo_desktop::accessibility::{Snapshot, perform};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::Window;

use super::Signal;
use super::screen::Screen;

/// 支援技術との接続と、最後に渡した内容。
pub struct Accessibility {
	adapter: Adapter,
	last: Option<Snapshot>,
}

impl Accessibility {
	/// 接続を用意する。ウィンドウを表示する前に呼ぶ。
	pub fn new(
		event_loop: &ActiveEventLoop,
		window: &Window,
		proxy: EventLoopProxy<Signal>,
	) -> Self {
		Self {
			adapter: Adapter::with_event_loop_proxy(event_loop, window, proxy),
			last: None,
		}
	}

	/// 支援技術がつながっているときだけ、変わった内容を渡す。
	fn update(&mut self, read: impl FnOnce() -> Snapshot) {
		let last = &mut self.last;

		self.adapter.update_if_active(|| {
			let snapshot = read();
			let update = snapshot.update(last.as_ref());

			*last = Some(snapshot);
			update
		});
	}
}

impl Screen {
	/// ウィンドウの出来事を、支援技術との接続にも見せる。
	pub fn observe(&mut self, event: &WindowEvent) {
		self.accessibility
			.adapter
			.process_event(&self.window, event);
	}

	/// 支援技術からの問い合わせと操作を処理する。
	pub fn accessibility_event(&mut self, event: Request) {
		match event {
			Request::InitialTreeRequested => {
				self.accessibility.last = None;
				self.sync_accessibility();
			}
			Request::ActionRequested(request) => self.perform(request),
			Request::AccessibilityDeactivated => self.accessibility.last = None,
		}
	}

	/// 描いた後の読み上げ情報を渡す。
	pub fn sync_accessibility(&mut self) {
		let (host, status) = (&self.host, &self.status);
		let (title, scale) = (&self.title, self.scale);

		self.accessibility.update(|| Snapshot {
			nodes: host
				.as_ref()
				.map_or_else(Vec::new, |host| host.engine.semantics()),
			status: status.message().map(str::to_owned),
			title: title.clone(),
			scale,
		});
	}

	/// 支援技術からの操作を Engine に渡す。
	fn perform(&mut self, request: ActionRequest) {
		self.drive(|host| perform(host, &request));
	}
}
