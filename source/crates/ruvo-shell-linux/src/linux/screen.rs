//! 1つのウィンドウと、その中で動く Engine。
//!
//! 主な機能
//! - ウィンドウの作成と、Engine、開発サーバーへの接続の開始
//! - 画面の状態の変化の通知
//!
//! 依頼の反映と描画は requests.rs、入力の渡し方は input.rs と keyboard.rs、IME は ime.rs、
//! 読み上げは accessibility.rs に分けている。

use ruvo_platform::msg;
use std::rc::Rc;

#[cfg(not(feature = "development"))]
use ruvo_desktop::Bundle;
#[cfg(feature = "development")]
use ruvo_desktop::{Connection, LinkEvent};
use ruvo_desktop::{Host, keyboard::Keyboard, mouse::Buttons};
use ruvo_platform::{Event, Lifecycle, Modifiers, Point, TextInput, Viewport};
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::platform::wayland::{ActiveEventLoopExtWayland, WindowAttributesExtWayland};
use winit::window::{Icon, Window};

use super::Signal;
use super::accessibility::Accessibility;
use super::canvas::Canvas;
use super::clock::Clock;
use super::os::LinuxOs;
use super::settings::Settings;
use super::status::Status;

/// 最初のウィンドウの大きさと、縮められる下限。
const SIZE: LogicalSize<f64> = LogicalSize::new(800.0, 600.0);
const MIN_SIZE: LogicalSize<f64> = LogicalSize::new(200.0, 150.0);

/// デスクトップに見せる、アプリの名前と識別子。
pub struct Identity<'a> {
	pub name: &'a str,
	pub identifier: &'a str,
	/// 一辺 256 画素の RGBA。X11 のウィンドウに使う。Wayland は `.desktop` の指定を使う。
	pub icon: Option<&'a [u8]>,
}

/// ウィンドウと、その中の状態。
pub struct Screen {
	pub(super) host: Option<Host>,
	#[cfg(feature = "development")]
	pub(super) connection: Option<Connection>,
	pub(super) accessibility: Accessibility,
	pub(super) canvas: Canvas,
	pub(super) window: Rc<Window>,
	pub(super) title: String,
	pub(super) status: Status,
	pub(super) clock: Clock,
	/// 描いた画素。確保し直さないように使い回す。
	pub(super) pixels: Vec<u8>,
	/// 最後に描いた画面の幅と高さ。画面が前と同じか、動画だけが進んだときに、同じ画素を使う。
	pub(super) painted: (u32, u32),
	/// `pixels` に、接続の状況などを重ねていないアプリの画面だけが残っているか。
	pub(super) intact: bool,
	/// 動画を重ねた画素。
	#[cfg(feature = "video")]
	pub(super) composed: Vec<u8>,
	/// 動画だけを描き直すよう、画面側に頼んであるか。
	#[cfg(feature = "video")]
	pub(super) advancing: bool,
	/// 音声と動画の再生。
	#[cfg(feature = "media")]
	pub(super) players: Rc<super::video::Players>,
	pub(super) size: PhysicalSize<u32>,
	/// 論理ピクセル1つあたりの物理ピクセル数。
	pub(super) scale: f64,
	settings: Settings,
	focused: bool,
	pub(super) hidden: bool,
	/// マウスの最後の位置。
	pub(super) cursor: Point,
	pub(super) buttons: Buttons,
	pub(super) keyboard: Keyboard,
	pub(super) modifiers: Modifiers,
	/// 編集中の欄。
	pub(super) input: Option<TextInput>,
	/// IME が変換中だと考えているか。
	pub(super) composing: bool,
}

impl Screen {
	/// ウィンドウを作って表示する。Engine はまだ動かさない。
	pub fn open(
		event_loop: &ActiveEventLoop,
		proxy: &EventLoopProxy<Signal>,
		identity: Identity<'_>,
		settings: Settings,
	) -> Result<Self, String> {
		let attributes = Window::default_attributes()
			.with_title(identity.name)
			.with_inner_size(SIZE)
			.with_min_inner_size(MIN_SIZE)
			.with_window_icon(
				identity
					.icon
					.and_then(|pixels| Icon::from_rgba(pixels.to_vec(), 256, 256).ok()),
			)
			// 支援技術との接続は、表示する前に用意する必要がある。
			.with_visible(false);
		// Wayland の app_id と、X11 の WM_CLASS の両方に使われる。
		let attributes =
			WindowAttributesExtWayland::with_name(attributes, identity.identifier, "ruvo");
		let window = event_loop
			.create_window(attributes)
			.map_err(|error| msg!("window.create", error))?;
		let window = Rc::new(window);
		let accessibility = Accessibility::new(event_loop, &window, proxy.clone());

		window.set_visible(true);
		let rate = window
			.current_monitor()
			.and_then(|monitor| monitor.refresh_rate_millihertz());

		Ok(Self {
			host: None,
			#[cfg(feature = "development")]
			connection: None,
			accessibility,
			canvas: Canvas::new(window.clone()),
			title: identity.name.to_owned(),
			status: Status::default(),
			clock: Clock::new(event_loop.is_wayland(), rate),
			pixels: Vec::new(),
			painted: (0, 0),
			intact: false,
			#[cfg(feature = "video")]
			composed: Vec::new(),
			#[cfg(feature = "video")]
			advancing: false,
			#[cfg(feature = "media")]
			players: Rc::default(),
			size: window.inner_size(),
			scale: window.scale_factor(),
			window,
			settings,
			focused: false,
			hidden: false,
			cursor: Point::default(),
			buttons: Buttons::default(),
			keyboard: Keyboard::default(),
			modifiers: Modifiers::default(),
			input: None,
			composing: false,
		})
	}

	/// 開発サーバーにつなぎ、Engine を始める。失敗した理由はウィンドウに出す。
	#[cfg(feature = "development")]
	pub fn start(&mut self, proxy: EventLoopProxy<Signal>) {
		let connection = Connection::start("linux", move || {
			// 画面のスレッドが終わっていれば、捨ててよい。
			let _ = proxy.send_event(Signal::Link);
		});

		match connection {
			Ok(connection) => {
				self.connection = Some(connection);
				self.status.inform(msg!("dev.connecting"));
			}
			Err(message) => {
				eprintln!("[error] {message}");
				self.status.inform(&message);
			}
		}

		let link = self.connection.as_ref().map(Connection::link);

		match Host::new(self.os(), self.viewport(), link) {
			Ok(host) => self.begin(host),
			Err(error) => {
				let message = msg!("engine.start", error.message);

				eprintln!("[error] {message}");
				self.status.fail(&message);
			}
		}

		self.clock.request_frame();
	}

	/// 同梱したアプリを始める。
	#[cfg(not(feature = "development"))]
	pub fn start(&mut self, bundle: &Bundle) -> Result<(), String> {
		let host = Host::new(self.os(), self.viewport(), bundle)
			.map_err(|error| msg!("app.start", error.message))?;

		self.begin(host);
		self.clock.request_frame();
		Ok(())
	}

	/// Engine に渡す、Linux の操作を作る。
	fn os(&self) -> Box<LinuxOs> {
		Box::new(LinuxOs {
			#[cfg(feature = "media")]
			players: self.players.clone(),
			..LinuxOs::default()
		})
	}

	/// Engine に、今のウィンドウの状態を伝える。
	fn begin(&mut self, host: Host) {
		self.host = Some(host);
		self.update_lifecycle();
		self.drive(|host| host.engine.handle(Event::WindowFocus(false)));
	}

	/// 開発サーバーから届いたものをすべて処理する。
	#[cfg(feature = "development")]
	pub fn receive_link_events(&mut self) {
		while let Some(event) = self.connection.as_ref().and_then(Connection::take_event) {
			match event {
				LinkEvent::Connected => self.status.inform(msg!("dev.waiting")),
				LinkEvent::Message(json) => {
					self.drive(|host| host.receive(&json));
				}
				// 一度でも表示していれば、つなぎ直す間もその画面を保つ。
				LinkEvent::Disconnected(reason) => {
					eprintln!("[warn] {}", msg!("dev.disconnected", reason));
					self.status.inform(msg!("dev.retrying"));
				}
			}

			self.clock.request_frame();
		}
	}

	/// 今の画面の状態を作る。
	fn viewport(&self) -> Viewport {
		let size = self.size.to_logical::<f32>(self.scale);
		let mut viewport = Viewport::new(size.width, size.height, self.scale as f32);

		self.settings.apply(&mut viewport);
		viewport
	}

	/// 画面の状態の変化を伝え、すぐ描き直す。
	fn update_viewport(&mut self) {
		if self.size.width == 0 || self.size.height == 0 {
			return;
		}

		let viewport = self.viewport();

		self.drive(|host| host.engine.handle(Event::Viewport(viewport)));
		self.clock.request_frame_now();
	}

	/// 大きさが変わった。利用者が端を動かしている間も続けて呼ばれる。
	pub(super) fn resized(&mut self, size: PhysicalSize<u32>) {
		self.size = size;
		self.update_viewport();
	}

	/// 倍率の違う画面へ移ったか、倍率の設定が変わった。大きさの変化は別に届く。
	pub(super) fn rescaled(&mut self, scale: f64) {
		self.scale = scale;
		self.size = self.window.inner_size();
		self.update_viewport();
	}

	/// デスクトップの表示の設定を反映する。
	pub fn set_settings(&mut self, settings: Settings) {
		self.settings = settings;
		self.update_viewport();
	}

	/// 点がウィンドウの中にあるかを返す。
	pub(super) fn contains(&self, point: Point) -> bool {
		let size = self.size.to_logical::<f32>(self.scale);

		(0.0..size.width).contains(&point.x) && (0.0..size.height).contains(&point.y)
	}

	/// キーボードの入力を受けられるかを伝える。
	pub(super) fn set_focused(&mut self, focused: bool) {
		self.focused = focused;

		if !focused {
			self.commit_composing();
			self.forget_keys();
			// Engine も押している操作を取り消すので、後で届く「離した」は伝えない。
			self.buttons.cancel();
		}

		self.update_lifecycle();
		self.drive(|host| host.engine.handle(Event::WindowFocus(focused)));
	}

	/// ほかのウィンドウに完全に隠れたかを伝える。X11 だけが知らせてくる。
	pub(super) fn set_hidden(&mut self, hidden: bool) {
		self.hidden = hidden;
		self.update_lifecycle();
	}

	/// 見えているか、操作できるかを Engine に伝える。
	fn update_lifecycle(&mut self) {
		let state = match (self.hidden, self.focused) {
			(true, _) => Lifecycle::Background,
			(false, true) => Lifecycle::Active,
			(false, false) => Lifecycle::Inactive,
		};

		self.drive(|host| host.engine.handle(Event::Lifecycle(state)));
	}
}
