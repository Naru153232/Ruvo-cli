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

use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Weak;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, sel};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::CADisplayLink;
#[cfg(feature = "development")]
use ruvo_dev_client::{DevConfig, DevLink, LinkEvent};
use ruvo_platform::{Event, Viewport};
#[cfg(feature = "development")]
use ruvo_protocol::ServerMessage;

use super::controller::RootController;
use super::host::Host;

/// シミュレーターで明示された場合だけ起動の区間を記録する。アプリのデータは出力しない。
pub(super) fn launch_mark(phase: &'static str) {
	use std::sync::OnceLock;
	use std::time::Instant;

	if !cfg!(target_abi = "sim") {
		return;
	}
	static START: OnceLock<Option<Instant>> = OnceLock::new();
	if let Some(start) = START.get_or_init(|| {
		(std::env::var("RUVO_LAUNCH_TIMING").as_deref() == Ok("1")).then(Instant::now)
	}) {
		eprintln!(
			"[ruvo launch] {:.1}ms {phase}",
			start.elapsed().as_secs_f64() * 1000.0
		);
	}
}

impl RootController {
	/// Engine を作り、開発時だけサーバーにつなぐ。失敗しても、画面の大きさが変わるたびに
	/// やり直すことはしない。
	pub fn start(&self, viewport: Viewport) {
		#[cfg(not(feature = "development"))]
		if self.wait_for_launch() {
			return;
		}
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
				self.show_welcome(&message);
				None
			}
		};

		// アプリの最初の処理が受け取り口を登録すると、残っていた出来事がすぐに届くので、
		// 送り先を先に決める。届く値はメインキューに積まれ、Engine ができた後に渡る。
		#[cfg(feature = "native")]
		self.watch_native();

		launch_mark("engine-start");
		match Host::new(
			viewport,
			#[cfg(feature = "media")]
			self.media_players(),
			#[cfg(feature = "development")]
			link.clone(),
		) {
			Ok(host) => {
				launch_mark("engine-ready");
				self.ivars().events.install(host);

				#[cfg(feature = "development")]
				{
					*self.ivars().link.borrow_mut() = link;
				}

				let state = self.ivars().lifecycle.get();

				self.drive_now(|host| {
					host.engine.handle(Event::Lifecycle(state));
					// 起動画面を待つ間に前面へ移った場合、先に届いた通知を補う。
					#[cfg(not(feature = "development"))]
					if state == ruvo_platform::Lifecycle::Active {
						host.engine.handle(Event::WindowFocus(true));
					}
				});
				self.flush_links();
				#[cfg(feature = "notifications")]
				self.flush_notifications();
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

		self.show_welcome(msg!("dev.connecting"));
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
					self.show_welcome(msg!("dev.waiting_ios"));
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

				if self.text_view().has_welcome() {
					self.show_welcome(msg!("dev.retrying"));
				}
			}
		}
	}

	/// まだ画面がない間の、ロゴ入りの案内を表示する。
	#[cfg(feature = "development")]
	fn show_welcome(&self, message: &str) {
		self.text_view().set_welcome(message);
	}

	/// 説明を中央に表示する。`None` で消す。
	pub(super) fn show_status(&self, message: Option<&str>) {
		#[cfg(not(feature = "development"))]
		if message.is_some() {
			self.finish_launch();
		}
		self.text_view().set_status(message);
	}
}

#[cfg(not(feature = "development"))]
impl RootController {
	/// OS が起動画面を外しても、最初の画素が届くまでは同じ Storyboard を表示する。
	#[allow(deprecated)] // UIStoryboard の非推奨指定は visionOS 向け。このホストは iOS 専用。
	pub(super) fn show_launch(&self, container: &objc2_ui_kit::UIView) {
		use objc2_foundation::{NSBundle, NSString};
		use objc2_ui_kit::{NSObjectUIAccessibility, UIStoryboard, UIViewAutoresizing};

		let bundle = NSBundle::mainBundle();
		let Some(name) = bundle
			.objectForInfoDictionaryKey(&NSString::from_str("UILaunchStoryboardName"))
			.and_then(|value| value.downcast::<NSString>().ok())
		else {
			return;
		};
		// CLI で組み込んだ起動画面だけを読み込む。
		if !name.to_string().starts_with("RuvoLaunch-")
			|| bundle
				.pathForResource_ofType(Some(&name), Some(&NSString::from_str("storyboardc")))
				.is_none()
		{
			return;
		}

		let storyboard = UIStoryboard::storyboardWithName_bundle(&name, Some(&bundle), self.mtm());
		let Some(screen) = storyboard.instantiateInitialViewController() else {
			return;
		};
		let Some(view) = screen.view() else {
			return;
		};
		self.addChildViewController(&screen);
		view.setUserInteractionEnabled(false);
		view.setAccessibilityElementsHidden(true, self.mtm());
		view.setFrame(container.bounds());
		view.setAutoresizingMask(
			UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
		);
		container.addSubview(&view);
		screen.didMoveToParentViewController(Some(self));
		self.ivars().launch.replace(Some(screen));
		launch_mark("storyboard-attached");
	}

	/// 初回のレイアウト内で JS を評価すると、起動画面もその完了まで表示されない。
	/// iOS 18 以降では最初の画面更新を送った後に一度だけ初期化を予約する。
	fn wait_for_launch(&self) -> bool {
		use block2::RcBlock;
		use objc2_ui_kit::{UIUpdateActionPhase, UIUpdateInfo, UIUpdateLink};
		use std::ptr::NonNull;

		let state = self.ivars();
		if state.launch_update.borrow().is_some() {
			return true;
		}
		if state.launch.borrow().is_none()
			|| state.display_link.borrow().is_some()
			|| state.lifecycle.get() == ruvo_platform::Lifecycle::Background
			|| state.closed.get()
			|| !objc2::available!(ios = 18.0, ..)
		{
			return false;
		}

		let link = UIUpdateLink::updateLinkForView(self.text_view());
		let controller = Weak::from_retained(&self.retain());
		let committed = RcBlock::new(move |_: NonNull<UIUpdateLink>, _: NonNull<UIUpdateInfo>| {
			ruvo_host_apple::callback(|| {
				let Some(owner) = controller.load() else {
					return;
				};
				let Some(link) = owner.ivars().launch_update.borrow().clone() else {
					return;
				};
				link.setEnabled(false);
				launch_mark("storyboard-committed");
				// UIKit の更新処理を抜けてからメインスレッドで起動する。
				let screen = MainThreadBound::new(controller.clone(), owner.mtm());
				DispatchQueue::main().exec_async(move || {
					ruvo_host_apple::callback(|| {
						if let Some(mtm) = MainThreadMarker::new()
							&& let Some(owner) = screen.get(mtm).load()
						{
							owner.start_after_launch();
						}
					});
				});
			});
		});
		link.addActionToPhase_handler(
			&UIUpdateActionPhase::afterCATransactionCommit(self.mtm()),
			&committed,
		);
		state.launch_update.replace(Some(link.clone()));
		link.setRequiresContinuousUpdates(true);
		link.setEnabled(true);
		true
	}

	/// 閉じた画面では起動しない。待機中の回転やセーフエリアの変化は最新値だけを使う。
	pub(super) fn start_after_launch(&self) {
		let Some(link) = self.ivars().launch_update.take() else {
			return;
		};
		link.setEnabled(false);
		if let Some(viewport) = self.ivars().viewport.get() {
			self.in_order(move |screen| screen.start_now(viewport));
		}
	}

	/// 最初の描画と同じ更新で外す。起動できなかったときはエラー表示を隠さない。
	pub(super) fn finish_launch(&self) {
		if let Some(screen) = self.ivars().launch.take() {
			launch_mark("storyboard-removed");
			screen.willMoveToParentViewController(None);
			if let Some(view) = screen.viewIfLoaded() {
				view.removeFromSuperview();
			}
			screen.removeFromParentViewController();
		}
	}
}
