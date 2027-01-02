//! Engine と開発サーバーへの接続を始める。
//!
//! 主な機能
//! - 接続情報の読み取り
//! - 通信用のスレッドからメインスレッドへの受け渡し
//! - 画面の更新に合わせた描画の準備
//! - Engine と通信の終了

use ruvo_platform::msg;
#[cfg(feature = "development")]
use std::rc::Rc;
#[cfg(feature = "development")]
use std::sync::Arc;

#[cfg(feature = "development")]
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Weak;
use objc2::runtime::NSObjectProtocol;
use objc2::{DefinedClass, Message, sel};
#[cfg(feature = "development")]
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};
#[cfg(feature = "development")]
use ruvo_dev_client::{DevConfig, DevLink, LinkEvent};
use ruvo_platform::Event;

use super::host::Host;
use super::view::HostView;

impl HostView {
	/// Engine を作り、開発時だけサーバーにつなぐ。ウィンドウに入れてから一度だけ呼ぶ。
	pub fn start(&self) {
		self.in_order(Self::start_now);
	}

	/// 起動中に AppKit から届いた入力は待ち行列に残り、Engine ができた後に順番に渡る。
	fn start_now(&self) {
		let Some(viewport) = self.read_viewport() else {
			eprintln!("[error] {}", msg!("window.size"));
			return;
		};

		// 起動中に大きさが変わったら、その値を後から送れるように、先に控える。
		self.ivars().viewport.set(Some(viewport));
		self.watch_failures();
		self.observe_settings();
		self.start_display_link();
		#[cfg(feature = "development")]
		let link = match self.connect() {
			Ok(link) => Some(Rc::new(link)),
			Err(message) => {
				eprintln!("[error] {message}");
				self.show_status(Some(&message));
				None
			}
		};

		// 最初の処理の間に届く値を捨てないよう、送り先を先に決める。
		#[cfg(feature = "native")]
		self.watch_native();

		match Host::new(
			viewport,
			#[cfg(feature = "media")]
			self.media_players(),
			#[cfg(feature = "development")]
			link.clone(),
		) {
			Ok(host) => {
				let ivars = self.ivars();

				ivars.events.install(host);
				#[cfg(feature = "development")]
				ivars.link.replace(link);
				ivars.pressure.replace(Some(super::pressure::watch(self)));
				let state = ivars.lifecycle.get();
				let focused = self.window().is_some_and(|window| window.isKeyWindow());

				self.drive_now(|host| {
					host.engine.handle(Event::Lifecycle(state));
					host.engine.handle(Event::WindowFocus(focused));
				});

				#[cfg(not(feature = "development"))]
				if state != ruvo_platform::Lifecycle::Active {
					self.draw();
				}
			}
			Err(error) => {
				let message = msg!("engine.start", error.message);

				eprintln!("[error] {message}");
				self.show_status(Some(&message));
			}
		}
	}

	/// AppKit の呼び出しの中で処理が失敗したら、画面を描き直して整合を取り戻す。
	fn watch_failures(&self) {
		let view = Weak::from_retained(&self.retain());

		ruvo_host_apple::on_callback_failure(move || {
			if let Some(view) = view.load() {
				view.recover();
			}
		});
	}

	/// 「視差効果を減らす」の設定の変化を受け取る。
	fn observe_settings(&self) {
		let center = NSWorkspace::sharedWorkspace().notificationCenter();

		// SAFETY: settingsChanged: は通知を1つ受け取る、このクラスのメソッドである。
		// 通知センターは観察者を弱く参照するので、破棄した後に呼ばれることはない。
		unsafe {
			center.addObserver_selector_name_object(
				self,
				sel!(settingsChanged:),
				Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
				None,
			);
		}
	}

	/// 画面更新の通知を、止めた状態で用意する。macOS 14 より前では、代わりにタイマーを使う。
	fn start_display_link(&self) {
		if !self.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
			return;
		}

		// SAFETY: tick: は CADisplayLink を1つ受け取る、このクラスのメソッドである。
		let link = unsafe { self.displayLinkWithTarget_selector(self, sel!(tick:)) };

		link.setPaused(true);
		// SAFETY: メインスレッドの実行ループに登録する。定数の参照は変更されない。
		unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
		self.ivars().display_link.replace(Some(link));
	}

	/// 再生の変化を Engine に届ける部品を作る。
	#[cfg(feature = "media")]
	fn media_players(&self) -> ruvo_media_apple::Players {
		let view = Weak::from_retained(&self.retain());

		ruvo_media_apple::Players::new(Box::new(move |id, event| {
			if let Some(view) = view.load() {
				view.drive(move |host| host.engine.media_event(id, event));
			}
		}))
	}

	/// 開発サーバーへの接続を始める。
	#[cfg(feature = "development")]
	fn connect(&self) -> Result<DevLink, String> {
		let config = DevConfig::from_env().map_err(|e| e.to_string())?;

		self.show_status(Some(msg!("dev.connecting")));
		// 別スレッドには弱参照だけを渡し、使うのも解放するのもメインスレッドに限る。
		let view = Weak::from_retained(&self.retain());
		let view = Arc::new(MainThreadBound::new(view, self.mtm()));

		DevLink::start(config, "macos", move |event| {
			let view = view.clone();

			DispatchQueue::main().exec_async(move || {
				ruvo_host_apple::callback(move || {
					let Some(mtm) = MainThreadMarker::new() else {
						return;
					};

					if let Some(view) = view.get(mtm).load() {
						view.link_event(event);
					}
				});
			});
		})
		.map_err(|e| msg!("net.start_ios", e))
	}

	/// 接続の状態と、届いたメッセージを処理する。
	#[cfg(feature = "development")]
	fn link_event(&self, event: LinkEvent) {
		match event {
			LinkEvent::Connected => self.show_status(Some(msg!("dev.waiting"))),
			LinkEvent::Message(json) => {
				self.drive(move |host| host.receive(&json));

				// 背面のウィンドウでも支援技術が編集直後の内容を読めるようにする。
				if self.ivars().lifecycle.get() != ruvo_platform::Lifecycle::Active {
					self.draw();
				}
			}
			// 一度でも表示していれば、つなぎ直す間もその画面を保つ。
			LinkEvent::Disconnected(reason) => {
				eprintln!("[warn] {}", msg!("dev.disconnected", reason));
				self.show_status(Some(msg!("dev.retrying")));
			}
		}
	}

	/// 通信、タイマー、描画を止め、Engine を破棄する。
	///
	/// CADisplayLink はこのビューを保持するので、止めないと解放されない。ほかの処理の途中なら、
	/// 先に届いた分を終えてから止める。
	pub fn shut_down(&self) {
		self.in_order(Self::stop);
	}

	/// 順番を取ってから止める。この後に残っている入力は、Engine がないので捨てられる。
	fn stop(&self) {
		let ivars = self.ivars();

		#[cfg(feature = "camera")]
		self.abandon_camera();

		if let Some(link) = ivars.display_link.take() {
			link.invalidate();
		}

		for timer in [ivars.wake.take(), ivars.frame_timer.take()]
			.into_iter()
			.flatten()
		{
			timer.invalidate();
		}

		ivars.pressure.take();
		#[cfg(feature = "development")]
		ivars.link.take();
		#[cfg(feature = "mac")]
		self.close_features();
		ivars.events.close();
	}
}
