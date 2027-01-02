//! ウィンドウの作成と、イベントの振り分け。
//!
//! 主な機能
//! - 起動時のウィンドウの作成と、閉じたときの後片付け
//! - ウィンドウの出来事と、ほかのスレッドからの知らせの受け渡し
//! - 次に起きる時刻の指定

#[cfg(not(feature = "development"))]
use ruvo_desktop::Bundle;
use ruvo_desktop::Host;
#[cfg(not(feature = "development"))]
use ruvo_platform::msg;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::WindowId;

use super::Signal;
use super::screen::{Identity, Screen};
use super::settings::Settings;

/// 開発版のウィンドウに付ける名前。
#[cfg(feature = "development")]
const DEVELOPMENT_NAME: &str = "Ruvo";
/// 開発版をデスクトップが区別するための識別子。
#[cfg(feature = "development")]
const DEVELOPMENT_ID: &str = "dev.ruvo.shell.linux";

/// アプリ全体の状態。
pub struct App {
	proxy: EventLoopProxy<Signal>,
	settings: Settings,
	screen: Option<Screen>,
	/// ウィンドウを作れなかった理由。
	failure: Option<String>,
	#[cfg(not(feature = "development"))]
	bundle: Bundle,
}

impl App {
	/// 開発版を作る。
	#[cfg(feature = "development")]
	pub fn new(proxy: EventLoopProxy<Signal>) -> Result<Self, String> {
		Ok(Self {
			proxy,
			settings: Settings::default(),
			screen: None,
			failure: None,
		})
	}

	/// 配布版を作る。アプリは、実行ファイルの隣の `resources` から読む。
	#[cfg(not(feature = "development"))]
	pub fn new(proxy: EventLoopProxy<Signal>) -> Result<Self, String> {
		let bundle = std::env::current_exe()
			.and_then(|path| Bundle::read(&path.with_file_name("resources")))
			.map_err(|error| msg!("app.bundle_read_colon", error))?;

		Ok(Self {
			proxy,
			settings: Settings::default(),
			screen: None,
			failure: None,
			bundle,
		})
	}

	/// 起動に失敗していれば、その理由を返す。
	pub fn finish(self) -> Result<(), String> {
		self.failure.map_or(Ok(()), Err)
	}

	/// ウィンドウを作り、Engine を始める。
	fn open(&self, event_loop: &ActiveEventLoop) -> Result<Screen, String> {
		#[cfg(feature = "development")]
		let identity = Identity {
			name: DEVELOPMENT_NAME,
			identifier: DEVELOPMENT_ID,
			icon: None,
		};
		#[cfg(not(feature = "development"))]
		let identity = Identity {
			name: &self.bundle.name,
			identifier: &self.bundle.identifier,
			icon: self.bundle.window_icon.as_deref(),
		};
		let mut screen = Screen::open(event_loop, &self.proxy, identity, self.settings)?;

		#[cfg(feature = "development")]
		screen.start(self.proxy.clone());
		#[cfg(not(feature = "development"))]
		screen.start(&self.bundle)?;

		Ok(screen)
	}
}

impl ApplicationHandler<Signal> for App {
	/// 最初の呼び出しでウィンドウを作る。Linux では一度しか呼ばれない。
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if self.screen.is_some() {
			return;
		}

		match self.open(event_loop) {
			Ok(screen) => self.screen = Some(screen),
			Err(message) => {
				self.failure = Some(message);
				event_loop.exit();
			}
		}
	}

	/// ほかのスレッドからの知らせを処理する。
	fn user_event(&mut self, _event_loop: &ActiveEventLoop, signal: Signal) {
		// ウィンドウより先に設定が届くことがあるので、作るときのために覚えておく。
		if let Signal::Settings(settings) = signal {
			self.settings = settings;
		}

		let Some(screen) = &mut self.screen else {
			return;
		};

		match signal {
			#[cfg(feature = "development")]
			Signal::Link => screen.receive_link_events(),
			// 届いたものは、Host が処理のたびに受け取る。
			#[cfg(feature = "native")]
			Signal::Native => {
				screen.drive(|_| ());
			}
			Signal::Accessibility(event) => screen.accessibility_event(event.window_event),
			Signal::Settings(settings) => screen.set_settings(settings),
			Signal::MemoryWarning => {
				screen.drive(Host::release_memory);
			}
		}
	}

	/// ウィンドウの出来事を処理する。
	fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
		let Some(screen) = &mut self.screen else {
			return;
		};

		screen.observe(&event);

		match event {
			WindowEvent::CloseRequested | WindowEvent::Destroyed => event_loop.exit(),
			WindowEvent::RedrawRequested => screen.draw(),
			event => screen.handle(event),
		}
	}

	/// 時刻の来た処理をし、次の時刻まで休む。
	fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
		let next = self.screen.as_mut().and_then(Screen::tick);

		event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
	}

	/// 画面への接続が閉じる前に、ウィンドウと描画面、Engine、通信を手放す。
	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		self.screen = None;
	}
}
