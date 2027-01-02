//! Engine と開発サーバーへの接続を始める。
//!
//! 主な機能
//! - 接続情報の読み取り
//! - 通信用のスレッドからメインスレッドへの受け渡し
//! - 画面の更新に合わせた描画の準備
//! - 表示できるものがない間の説明の表示

use ruvo_platform::msg;
#[cfg(feature = "development")]
use std::rc::Rc;
#[cfg(feature = "development")]
use std::sync::Arc;

#[cfg(feature = "development")]
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Weak;
use objc2::{DefinedClass, Message, sel};
#[cfg(feature = "development")]
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::CADisplayLink;
#[cfg(feature = "development")]
use ruvo_dev_client::{DevConfig, DevLink, LinkEvent};
use ruvo_platform::{Event, Viewport};
#[cfg(feature = "development")]
use ruvo_protocol::ServerMessage;

use super::controller::RootController;
use super::host::Host;

impl RootController {
	/// Engine を作り、開発時だけサーバーにつなぐ。失敗しても、画面の大きさが変わるたびに
	/// やり直すことはしない。
	pub fn start(&self, viewport: Viewport) {
		self.in_order(move |screen| screen.start_now(viewport));
	}

	/// 起動中に UIKit から届いた入力は待ち行列に残り、Engine ができた後に順番に渡る。
	fn start_now(&self, viewport: Viewport) {
		if self.ivars().closed.get() {
			return;
		}

		if self.ivars().display_link.borrow().is_some() {
			// 起動の途中で画面の大きさが変わった。作り終えた Engine に今の値を渡す。
			self.drive_now(|host| {
				host.engine.handle(Event::Viewport(viewport));
			});
			return;
		}

		self.watch_failures();
		self.start_display_link();
		#[cfg(feature = "development")]
		let link = match self.connect() {
			Ok(link) => Some(Rc::new(link)),
			Err(message) => {
				self.show_status(Some(&message));
				None
			}
		};

		match Host::new(
			viewport,
			#[cfg(feature = "media")]
			self.media_players(),
			#[cfg(feature = "development")]
			link.clone(),
		) {
			Ok(host) => {
				self.ivars().events.install(host);

				#[cfg(feature = "development")]
				{
					*self.ivars().link.borrow_mut() = link;
				}

				let state = self.ivars().lifecycle.get();

				self.drive_now(|host| {
					host.engine.handle(Event::Lifecycle(state));
				});
				self.flush_links();
				#[cfg(feature = "notifications")]
				self.flush_notifications();
				#[cfg(feature = "native")]
				self.watch_native();
			}
			Err(error) => {
				self.show_status(Some(&msg!("engine.start", error.message)));
			}
		}
	}

	/// UIKit の呼び出しの中で処理が失敗したら、画面を描き直して整合を取り戻す。
	fn watch_failures(&self) {
		let controller = Weak::from_retained(&self.retain());

		ruvo_host_apple::on_callback_failure(move || {
			if let Some(controller) = controller.load() {
				controller.recover();
			}
		});
	}

	/// 画面更新の通知を、止めた状態で用意する。
	fn start_display_link(&self) {
		// SAFETY: tick: は CADisplayLink を1つ受け取る、このクラスのメソッドである。
		let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(self, sel!(tick:)) };

		link.setPaused(true);
		// SAFETY: メインスレッドの実行ループに登録する。定数の参照は変更されない。
		unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
		*self.ivars().display_link.borrow_mut() = Some(link);
	}

	/// 再生の変化を Engine に届ける部品を作る。
	#[cfg(feature = "media")]
	fn media_players(&self) -> ruvo_media_apple::Players {
		let controller = Weak::from_retained(&self.retain());

		ruvo_media_apple::Players::new(Box::new(move |id, event| {
			if let Some(controller) = controller.load() {
				controller.drive(move |host| host.engine.media_event(id, event));
			}
		}))
	}

	/// 開発サーバーへの接続を始める。
	#[cfg(feature = "development")]
	fn connect(&self) -> Result<DevLink, String> {
		let config = DevConfig::from_env().map_err(|e| e.to_string())?;

		self.show_status(Some(msg!("dev.connecting")));
		// 別スレッドには弱参照だけを渡し、使うのも解放するのもメインスレッドに限る。
		let controller = Weak::from_retained(&self.retain());
		let controller = Arc::new(MainThreadBound::new(controller, self.mtm()));

		DevLink::start(config, "ios", move |event| {
			let controller = controller.clone();

			DispatchQueue::main().exec_async(move || {
				ruvo_host_apple::callback(move || {
					let Some(mtm) = MainThreadMarker::new() else {
						return;
					};

					if let Some(controller) = controller.get(mtm).load() {
						controller.link_event(event);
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
			LinkEvent::Connected => {
				if self.text_view().has_status() {
					self.show_status(Some(msg!("dev.waiting_ios")));
				}
			}
			LinkEvent::Message(json) => match ServerMessage::from_json(&json) {
				Ok(ServerMessage::Update(update)) => {
					self.drive(move |host| host.engine.apply_update(update));
				}
				Ok(ServerMessage::Diagnostic { message }) => {
					if self.ivars().events.ready() {
						self.drive(move |host| host.diagnose(message));
					} else {
						self.show_status(message.as_deref());
					}
				}
				Err(error) => eprintln!("{}", msg!("dev.bad_response", error)),
			},
			// 一度でも表示していれば、つなぎ直す間もその画面を保つ。
			LinkEvent::Disconnected(reason) => {
				eprintln!("[warn] {}", msg!("dev.disconnected", reason));
			}
		}
	}

	/// 説明を中央に表示する。`None` で消す。
	fn show_status(&self, message: Option<&str>) {
		self.text_view().set_status(message);
	}
}
