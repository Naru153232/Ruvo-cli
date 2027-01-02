//! アプリとウィンドウの始まりから終わりまでを AppKit から受け取る。
//!
//! 主な機能
//! - ウィンドウの作成と、閉じたときの終了
//! - 前面、非アクティブ、背面の切り替わりの通知
//! - 大きさとフォーカスの変化の通知
//! - アプリを開いたリンクの受け取り

use std::cell::{OnceCell, RefCell};

#[cfg(feature = "notifications")]
use objc2::Message;
use objc2::rc::Retained;
#[cfg(feature = "notifications")]
use objc2::rc::Weak;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
	NSApplication, NSApplicationDelegate, NSBackingStoreType, NSWindow, NSWindowDelegate,
	NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_foundation::{
	NSArray, NSBundle, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
	NSString, NSURL,
};
use ruvo_platform::{Event, Lifecycle};

use super::menu;
use super::view::HostView;

/// 最初のウィンドウの、中身の大きさと最小の大きさ。
const SIZE: NSSize = NSSize::new(800.0, 600.0);
pub const MIN_SIZE: NSSize = NSSize::new(200.0, 150.0);

/// 表示中のウィンドウと、その中身。
pub struct Screen {
	window: Retained<NSWindow>,
	view: Retained<HostView>,
}

/// [`AppDelegate`] が持つ状態。
#[derive(Default)]
pub struct Ivars {
	screen: OnceCell<Screen>,
	/// ウィンドウを開く前に届いたリンク。
	links: RefCell<Vec<String>>,
}

/// 利用者に見せるアプリの名前。同梱版では `ruvo.config.ts` の名前が Info.plist に入る。
pub fn app_name() -> String {
	NSBundle::mainBundle()
		.objectForInfoDictionaryKey(&NSString::from_str("CFBundleDisplayName"))
		.and_then(|name| name.downcast::<NSString>().ok())
		.map_or_else(|| "Ruvo".to_owned(), |name| name.to_string())
}

ruvo_host_apple::guarded_class!(
	/// アプリとウィンドウの代理。ウィンドウを所有する。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	pub struct AppDelegate;

	unsafe impl NSObjectProtocol for AppDelegate {}

	unsafe impl NSApplicationDelegate for AppDelegate {
		/// 起動が終わったら、メニューとウィンドウを出す。
		#[unsafe(method(applicationDidFinishLaunching:))]
		fn did_finish_launching(&self, _notification: &NSNotification) {
			// ウィンドウを出せないまま動き続けても、利用者にも開発用の CLI にも終わりが分からない。
			on_panic!(std::process::abort());
			menu::install(self.mtm(), &app_name());
			// 通知から開いた場合の押下を受け取れるよう、起動の間に受け口を登録する。
			#[cfg(feature = "notifications")]
			ruvo_notifications_apple::listen(self.mtm());
			self.open_window();
			self.flush_links();
			#[cfg(feature = "notifications")]
			self.watch_notifications();
		}

		/// リンクで開かれた。停止中のアプリを開いたときは、起動が終わる前に届く。
		#[unsafe(method(application:openURLs:))]
		fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
			for url in urls.to_vec() {
				if let Some(link) = url.absoluteString() {
					self.ivars().links.borrow_mut().push(link.to_string());
				}
			}

			self.flush_links();
		}

		/// ウィンドウを閉じたら終了する。開発用の CLI も、これを見て終わる。
		#[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
		fn terminates_after_last_window(&self, _app: &NSApplication) -> bool {
			on_panic!(true);
			// 隠しただけのウィンドウを、閉じたと数えることがある。
			#[cfg(feature = "mac")]
			let ends = !self.keeps_running();
			#[cfg(not(feature = "mac"))]
			let ends = true;

			ends
		}

		/// Dock のアイコンを右クリックしたときの、アプリのメニュー。
		#[cfg(feature = "mac")]
		#[unsafe(method_id(applicationDockMenu:))]
		fn dock_menu(&self, _app: &NSApplication) -> Option<Retained<objc2_app_kit::NSMenu>> {
			self.ivars()
				.screen
				.get()
				.and_then(|screen| screen.view.dock_menu())
		}

		/// Dock のアイコンを押した。閉じて隠れているウィンドウを戻す。
		#[cfg(feature = "mac")]
		#[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
		fn handle_reopen(&self, _app: &NSApplication, visible: bool) -> bool {
			if let Some(screen) = self.ivars().screen.get().filter(|_| !visible) {
				screen.view.show_window();
			}

			true
		}

		/// 状態の復元に、安全な形式だけを使うことを伝える。
		#[unsafe(method(applicationSupportsSecureRestorableState:))]
		fn supports_secure_state(&self, _app: &NSApplication) -> bool {
			true
		}

		/// ほかのアプリから切り替わった。
		#[unsafe(method(applicationDidBecomeActive:))]
		fn did_become_active(&self, _notification: &NSNotification) {
			self.update_lifecycle();
		}

		/// ほかのアプリへ切り替わった。
		#[unsafe(method(applicationDidResignActive:))]
		fn did_resign_active(&self, _notification: &NSNotification) {
			self.update_lifecycle();
		}

		/// 終了する前に、Engine と通信を片付ける。
		#[unsafe(method(applicationWillTerminate:))]
		fn will_terminate(&self, _notification: &NSNotification) {
			self.shut_down();
		}
	}

	unsafe impl NSWindowDelegate for AppDelegate {
		/// 大きさが変わった。利用者が端を動かしている間も続けて呼ばれる。
		#[unsafe(method(windowDidResize:))]
		fn did_resize(&self, _notification: &NSNotification) {
			if let Some(screen) = self.ivars().screen.get() {
				screen.view.resized();
			}
		}

		/// イベントを一つ処理し終えた。入力先は、クリックでも Tab でもこの間に移る。
		#[unsafe(method(windowDidUpdate:))]
		fn did_update(&self, _notification: &NSNotification) {
			if let Some(screen) = self.ivars().screen.get() {
				screen.view.check_typing();
			}
		}

		/// 最小化、非表示、ほかのウィンドウの重なりなどで、見えるかどうかが変わった。
		#[unsafe(method(windowDidChangeOcclusionState:))]
		fn did_change_occlusion(&self, _notification: &NSNotification) {
			self.update_lifecycle();
		}

		/// キーボードの入力を受けられるようになった。
		#[unsafe(method(windowDidBecomeKey:))]
		fn did_become_key(&self, _notification: &NSNotification) {
			self.window_focus(true);
		}

		/// キーボードの入力を受けられなくなった。
		#[unsafe(method(windowDidResignKey:))]
		fn did_resign_key(&self, _notification: &NSNotification) {
			self.window_focus(false);
		}

		/// 閉じるボタンが押された。動かし続けるアプリでは、隠すだけにする。
		#[cfg(feature = "mac")]
		#[unsafe(method(windowShouldClose:))]
		fn should_close(&self, window: &NSWindow) -> bool {
			on_panic!(true);
			let keeps =
				(self.ivars().screen.get()).is_some_and(|screen| screen.view.keeps_running());

			if keeps {
				window.orderOut(None);
			}

			!keeps
		}

		/// 閉じられる。
		#[unsafe(method(windowWillClose:))]
		fn will_close(&self, _notification: &NSNotification) {
			self.shut_down();
		}
	}
);

impl AppDelegate {
	/// 作成する。
	pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
		let this = Self::alloc(mtm).set_ivars(Ivars::default());

		// SAFETY: NSObject の init の形と一致する。
		unsafe { msg_send![super(this), init] }
	}

	/// ウィンドウを閉じても、メニューバーに残って動き続けるか。
	#[cfg(feature = "mac")]
	fn keeps_running(&self) -> bool {
		(self.ivars().screen.get()).is_some_and(|screen| screen.view.keeps_running())
	}

	/// ウィンドウを作って前面に出し、Engine を始める。
	fn open_window(&self) {
		let mtm = self.mtm();
		let style = NSWindowStyleMask::Titled
			| NSWindowStyleMask::Closable
			| NSWindowStyleMask::Miniaturizable
			| NSWindowStyleMask::Resizable;
		let frame = NSRect::new(NSPoint::ZERO, SIZE);
		// SAFETY: 大きさは有限の正の値である。
		let window = unsafe {
			NSWindow::initWithContentRect_styleMask_backing_defer(
				NSWindow::alloc(mtm),
				frame,
				style,
				NSBackingStoreType::Buffered,
				false,
			)
		};

		// SAFETY: 閉じたときの解放を止める。Retained が所有しており、二重に解放しないためである。
		unsafe { window.setReleasedWhenClosed(false) };
		window.setTitle(&NSString::from_str(&app_name()));
		window.setContentMinSize(MIN_SIZE);
		window.center();

		let view = HostView::new(frame, mtm);

		window.setContentView(Some(&view));
		window.makeFirstResponder(Some(&view));
		let screen = Screen {
			window: window.clone(),
			view: view.clone(),
		};

		if self.ivars().screen.set(screen).is_err() {
			return;
		}

		// 代理は、表示した結果の通知から受け取れるように、中身を用意した後で設定する。
		window.setDelegate(Some(ProtocolObject::from_ref(self)));
		window.makeKeyAndOrderFront(None);
		// 端末から起動した場合も、ウィンドウを端末の手前に出す。
		#[allow(deprecated)]
		NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
		view.start();
	}

	/// 通知が押されたら Engine に渡せるようにする。
	#[cfg(feature = "notifications")]
	fn watch_notifications(&self) {
		let delegate = Weak::from_retained(&self.retain());

		ruvo_notifications_apple::set_wake(
			self.mtm(),
			Box::new(move || {
				if let Some(delegate) = delegate.load() {
					delegate.flush_notifications();
				}
			}),
		);
	}

	/// 押された通知を Engine に渡し、隠れているウィンドウを前に出す。
	#[cfg(feature = "notifications")]
	fn flush_notifications(&self) {
		let Some(screen) = self.ivars().screen.get() else {
			return;
		};

		// Engine ができる前に届いた分は残し、起動が終わったところで渡す。
		if !screen.view.ivars().events.ready() {
			return;
		}

		let pressed = ruvo_notifications_apple::take_pressed(self.mtm());

		if pressed.is_empty() {
			return;
		}

		for (id, link) in pressed {
			screen.view.drive(move |host| {
				host.engine
					.open_notification(id.as_deref(), link.as_deref())
			});
		}

		screen.window.makeKeyAndOrderFront(None);
	}

	/// 届いているリンクを順番に Engine へ渡し、隠れているウィンドウを前に出す。
	fn flush_links(&self) {
		let Some(screen) = self.ivars().screen.get() else {
			return;
		};

		// Engine ができる前に届いた分は残し、起動が終わったところで渡す。
		if !screen.view.ivars().events.ready() {
			return;
		}

		let links = self.ivars().links.take();

		if links.is_empty() {
			return;
		}

		for link in links {
			screen
				.view
				.drive(move |host| host.engine.open_link(&link));
		}

		screen.window.makeKeyAndOrderFront(None);
	}

	/// 見えているか、操作できるかを調べて Engine に伝える。
	fn update_lifecycle(&self) {
		let Some(screen) = self.ivars().screen.get() else {
			return;
		};
		let visible = screen
			.window
			.occlusionState()
			.contains(NSWindowOcclusionState::Visible);

		screen.view.lifecycle(if !visible {
			Lifecycle::Background
		} else if NSApplication::sharedApplication(self.mtm()).isActive() {
			Lifecycle::Active
		} else {
			Lifecycle::Inactive
		});
	}

	/// キーボードの入力を受けられるかを Engine に伝える。
	fn window_focus(&self, focused: bool) {
		let Some(screen) = self.ivars().screen.get() else {
			return;
		};

		if !focused {
			screen.view.release_keys();
			screen.view.cancel_press();
		}

		screen
			.view
			.drive(move |host| host.engine.handle(Event::WindowFocus(focused)));
	}

	/// Engine と通信を終わらせる。
	fn shut_down(&self) {
		if let Some(screen) = self.ivars().screen.get() {
			screen.view.shut_down();
		}
	}
}
