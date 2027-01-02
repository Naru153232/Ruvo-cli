//! Engine と、Android で使う部品を組み合わせる。
//!
//! 主な機能
//! - Engine の作成と、開発サーバーから届いた更新の適用
//! - 入力、ライフサイクル、描画面、メモリ警告の受け渡し
//! - Java 側に頼むことの取りまとめ
//!
//! JNI にも Android にも依存しない。どの操作の後でも、[`Host::take_output`] で依頼を受け取る。

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;
#[cfg(feature = "development")]
use std::sync::mpsc::{Receiver, channel};

#[cfg(feature = "development")]
use ruvo_dev_client::{DevLink, LinkEvent};
use ruvo_engine::{EditCommand, Engine, SelectionEnd};
use ruvo_js_quickjs::{Limits, QuickJsEngine};
use ruvo_platform::{
	Event, KeyEvent, Lifecycle, LogLevel, Platform, Point, PointerEvent, PointerKind, PointerPhase,
	TextInput, TextSelection, Viewport, WheelEvent,
};
#[cfg(feature = "development")]
use ruvo_protocol::ServerMessage;
use ruvo_render_cpu::CpuRenderer;
use ruvo_text_parley::ParleyText;

#[cfg(feature = "development")]
use crate::config;
use crate::keys;
use crate::motion::{ACTION_DOWN, Motion, Pointers};
use crate::output::Output;
use crate::platform::{AndroidPlatform, Requests};
use crate::services::{Services, Surface};
#[cfg(not(feature = "development"))]
use crate::startup::Parts;
use crate::text::{ImeSession, TextState};
use crate::viewport::WindowMetrics;

/// Android で動かす Engine。
pub type AndroidEngine = Engine<AndroidPlatform, QuickJsEngine, ParleyText>;

/// 開発版と配布版の既定値を、端末のヒープの目安に合わせる。
pub(crate) fn js_limits(memory_class: i32) -> Limits {
	let limits = if cfg!(feature = "development") {
		Limits::development()
	} else {
		Limits::packaged()
	};

	limits.with_memory_class(memory_class)
}

/// APK に同梱したスクリプトを読み直す。
#[cfg(not(feature = "development"))]
fn read_script(services: &dyn Services) -> Result<String, ruvo_platform::ScriptError> {
	let fail = |message: &str| ruvo_platform::ScriptError {
		message: message.to_owned(),
		..Default::default()
	};
	let bytes = services
		.application_script()
		.ok_or_else(|| fail(msg!("app.no_resources")))?;

	String::from_utf8(bytes).map_err(|_| fail(msg!("app.bad_encoding")))
}

/// 展開した画像の画素の合計の上限。超えると、画面外の画像から手放す。
const IMAGE_BYTES: usize = 96 * 1024 * 1024;

/// 続けて描けなかったときに、描画面を作り直す回数の上限。
const MAX_SURFACE_RETRIES: u32 = 3;

/// `onTrimMemory` の値。画面が見えなくなっただけで、メモリ不足とは限らない。
const TRIM_MEMORY_UI_HIDDEN: i32 = 20;

/// `onTrimMemory` の値。これ以上はメモリが足りない。
const TRIM_MEMORY_RUNNING_LOW: i32 = 10;

/// 触れただけとみなす動きの上限。Engine がスクロールを始める距離と同じ論理ピクセル。
const TAP_SLOP: f32 = 8.0;

/// 触れている指かペン。
struct Touch {
	id: u64,
	/// 触れ始めた位置。
	start: (f32, f32),
	/// 触れただけとみなす範囲を一度でも出たか。
	moved: bool,
}

/// 動いている Engine と、その入出力。UI スレッドだけで使う。
pub struct Host {
	engine: AndroidEngine,
	requests: Rc<RefCell<Requests>>,
	services: Rc<dyn Services>,
	#[cfg(feature = "development")]
	link: Option<Rc<DevLink>>,
	#[cfg(feature = "development")]
	inbox: Receiver<LinkEvent>,
	renderer: CpuRenderer,
	surface: Option<Box<dyn Surface>>,
	/// 続けて描けなかった回数。
	surface_failures: u32,
	recreate_surface: bool,
	/// 描く必要があるのに、まだ描いていない。
	dirty: bool,
	viewport: Viewport,
	lifecycle: Lifecycle,
	pointers: Pointers,
	/// 次に触れ始める指は、OS の部品から取り上げたもの。
	taking: bool,
	/// 触れている指とペン。
	touches: Vec<Touch>,
	ime: ImeSession,
	/// Java 側に伝えた、編集中の欄。
	input: Option<TextInput>,
	/// Java 側に伝えた、編集中の欄の番号。
	field: i32,
	/// IME が知っている文字と範囲。
	known_text: Option<TextState>,
	known_selection: [i32; 4],
	/// 入力欄の外で選んだ文字の位置。
	text_selection: Option<TextSelection>,
	restart_input: bool,
	show_keyboard: bool,
	/// 画面の代わりに表示する説明。
	status: Option<String>,
	status_changed: bool,
}

impl Host {
	/// Engine を作り、設定があれば開発サーバーにつなぐ。
	///
	/// `config` は接続設定のファイルの中身、`language` は `ja-JP` のような OS の言語。`notify` は、開発サーバーから何か届いたときに
	/// 通信用のスレッドから呼ばれるので、UI スレッドで [`Self::receive_pending`] を呼ぶ。
	#[cfg(feature = "development")]
	pub fn new(
		services: Rc<dyn Services>,
		config: Option<&str>,
		metrics: &WindowMetrics,
		language: &str,
		notify: impl Fn() + Send + 'static,
	) -> Result<Self, String> {
		// 起動に失敗したときの文も、端末の言語で出す。
		ruvo_platform::message::set_language(language);
		let viewport = metrics.viewport().ok_or(msg!("screen.unknown_size"))?;
		let (sender, inbox) = channel();
		let on_event = move |event| {
			// 受け取る側がなくなるのは終了するときだけなので、失敗は無視してよい。
			if sender.send(event).is_ok() {
				notify();
			}
		};
		let mut storage_scope = None;
		let link = config
			.ok_or_else(|| msg!("dev.server_missing_android").to_owned())
			.and_then(config::parse_with_scope)
			.and_then(|(config, scope)| {
				storage_scope = scope;
				DevLink::start(config, "android", on_event)
					.map_err(|error| msg!("net.start", error))
			});
		let (link, status) = match link {
			Ok(link) => (Some(Rc::new(link)), msg!("dev.connecting").to_owned()),
			Err(message) => (None, message),
		};
		let requests = Rc::<RefCell<Requests>>::default();
		let mut platform = AndroidPlatform::new(
			requests.clone(),
			services.clone(),
			link.clone(),
			storage_scope.as_deref(),
		);
		platform.set_locale(language);
		let mut text = ParleyText::new();

		text.set_language(language);
		let engine = QuickJsEngine::with_limits(js_limits(services.memory_class()))
			.and_then(|js| Engine::new(platform, js, text, viewport))
			.map_err(|error| msg!("engine.start", error.message))?;

		Ok(Self::assemble(
			engine,
			requests,
			services,
			viewport,
			link,
			inbox,
			Some(status),
		))
	}

	/// APK の中のファイルをこの場で評価し、開発サーバーを持たないホストを作る。
	#[cfg(not(feature = "development"))]
	pub fn from_files(
		services: Rc<dyn Services>,
		metrics: &WindowMetrics,
		language: &str,
		script: &str,
		resources: &[u8],
	) -> Result<Self, String> {
		// 起動に失敗したときの文も、端末の言語で出す。
		ruvo_platform::message::set_language(language);
		let limits = js_limits(services.memory_class());
		let parts = Parts::read_with_limits(script, resources, limits)
			.map_err(|error| msg!("engine.start", error.message))?;

		Self::from_parts(services, metrics, language, parts)
	}

	/// 用意の済んだ材料から、開発サーバーを持たないホストを作る。
	#[cfg(not(feature = "development"))]
	pub fn from_parts(
		services: Rc<dyn Services>,
		metrics: &WindowMetrics,
		language: &str,
		parts: Parts,
	) -> Result<Self, String> {
		ruvo_platform::message::set_language(language);
		let viewport = metrics.viewport().ok_or(msg!("screen.unknown_size"))?;
		let requests = Rc::<RefCell<Requests>>::default();
		let mut platform = AndroidPlatform::new(requests.clone(), services.clone());
		platform.set_locale(language);
		let mut text = ParleyText::with_fonts(parts.fonts);

		text.set_language(language);
		let mut engine = Engine::from_package(platform, parts.js, text, viewport, parts.resources)
			.map_err(|error| msg!("engine.start", error.message))?;
		let source = services.clone();

		// JS が上限を超えて止まったら、Engine が APK のアプリを起動し直す。
		engine.set_restart_source(move || read_script(source.as_ref()));

		Ok(Self::assemble(engine, requests, services, viewport, None))
	}

	/// 起動方法によらず、最初の描画と入力の準備を共通にする。
	fn assemble(
		engine: AndroidEngine,
		requests: Rc<RefCell<Requests>>,
		services: Rc<dyn Services>,
		viewport: Viewport,
		#[cfg(feature = "development")] link: Option<Rc<DevLink>>,
		#[cfg(feature = "development")] inbox: Receiver<LinkEvent>,
		status: Option<String>,
	) -> Self {
		let mut renderer = CpuRenderer::default();
		let decoder = services.clone();

		renderer.set_decoder(Rc::new(move |data, max| {
			decoder.decode_image_within(data, max)
		}));
		renderer.set_image_limit(IMAGE_BYTES);

		Self {
			engine,
			requests,
			services,
			#[cfg(feature = "development")]
			link,
			#[cfg(feature = "development")]
			inbox,
			renderer,
			surface: None,
			surface_failures: 0,
			recreate_surface: false,
			dirty: true,
			viewport,
			lifecycle: Lifecycle::Inactive,
			pointers: Pointers::default(),
			taking: false,
			touches: Vec::new(),
			ime: ImeSession::default(),
			input: None,
			field: 0,
			known_text: None,
			known_selection: [-1; 4],
			text_selection: None,
			restart_input: false,
			show_keyboard: false,
			status,
			status_changed: true,
		}
	}

	/// 開発サーバーから届いたものをすべて処理する。
	#[cfg(feature = "development")]
	pub fn receive_pending(&mut self) {
		while let Ok(event) = self.inbox.try_recv() {
			match event {
				LinkEvent::Connected if self.status.is_some() => {
					let message = msg!("dev.waiting_android");

					self.set_status(Some(message.to_owned()));
				}
				LinkEvent::Connected => {}
				LinkEvent::Message(json) => self.receive(&json),
				// 一度でも表示していれば、つなぎ直す間もその画面を保つ。
				LinkEvent::Disconnected(reason) => {
					let message = msg!("dev.disconnected", reason);

					self.services.log(LogLevel::Warn, &message);
				}
			}
		}
	}

	/// 開発サーバーから届いた更新を適用する。
	#[cfg(feature = "development")]
	pub fn receive(&mut self, json: &str) {
		match ServerMessage::from_json(json) {
			Ok(ServerMessage::Diagnostic { message }) => {
				self.requests.borrow_mut().update = Some(message.map_or(Ok(()), Err));
			}
			Ok(ServerMessage::Update(update)) => {
				self.set_status(None);
				self.engine.apply_update(update);
			}
			Err(error) => {
				let message = msg!("dev.bad_message", error);

				self.services.log(LogLevel::Error, &message);
			}
		}
	}

	/// 画面の状態を伝える。大きさが決まっていなければ何もしない。
	pub fn resize(&mut self, metrics: &WindowMetrics) {
		let Some(viewport) = metrics.viewport() else {
			return;
		};

		if self.viewport != viewport {
			self.viewport = viewport;
			self.engine.handle(Event::Viewport(viewport));
		}
	}

	/// アプリの状態を伝え、背面では通信を止める。
	pub fn lifecycle(&mut self, state: Lifecycle) {
		let previous = std::mem::replace(&mut self.lifecycle, state);

		if previous == state {
			return;
		}

		// OS からメモリ警告が来ないときも、背面で次の描画用の領域を手放す。
		if state == Lifecycle::Background {
			self.renderer.trim();
		}

		#[cfg(feature = "development")]
		if let Some(link) = &self.link {
			if state == Lifecycle::Background {
				link.pause();
			} else if previous == Lifecycle::Background {
				link.resume();
			}
		}

		self.engine.handle(Event::Lifecycle(state));
	}

	/// ウィンドウのフォーカスを伝える。
	pub fn window_focus(&mut self, focused: bool) {
		self.engine.handle(Event::WindowFocus(focused));
	}

	/// 頼まれていた時刻になったことを伝える。
	pub fn wake(&mut self) {
		self.engine.handle(Event::Wake);
	}

	/// 描画面を受け取る。`None` は、OS に返すことを表す。
	pub fn set_surface(&mut self, surface: Option<Box<dyn Surface>>) {
		if surface.is_some() {
			// 新しい描画面には、JS の時計だけが動いていても最初の絵が要る。
			self.engine.invalidate();
			self.dirty = true;
		}
		self.surface = surface;
	}

	/// OS が求めた描き直しでは、回転の前後で大きさが同じでも画素を渡し直す。
	pub fn draw(&mut self) {
		self.engine.invalidate();
		self.draw_frame();
	}

	/// 予約された画面を進め、部品と読み上げ情報も更新する必要があるかを返す。
	pub(crate) fn draw_frame(&mut self) -> bool {
		if !self.can_draw() {
			return false;
		}

		// 描いている間に出た次の描画の依頼を残せるよう、先に下ろす。
		self.dirty = false;
		self.engine.enable_scroll_layer();

		if self.engine.frame_for_display().is_none() {
			return false;
		}

		// 読み上げは Java 側で更新する。移動の記録を残すと、その後も毎回描き直す。
		self.engine.take_scrolled();
		self.renderer.set_scroll_layer(self.engine.scroll_layer());

		// 画素が前と同じなら描画面はそのまま残し、部品と読み上げ情報だけを更新させる。
		// 描画面の作り直しと OS の描き直しの依頼は、必ず変化として届く。
		if !self.engine.take_repaint() {
			self.presented();
			return true;
		}

		let frame = self.renderer.draw(self.engine.last_frame());
		let Some(surface) = &mut self.surface else {
			return false;
		};
		let Err(error) = surface.present(frame) else {
			self.surface_failures = 0;
			self.presented();
			return true;
		};

		self.surface = None;
		self.dirty = true;
		self.surface_failures += 1;
		self.recreate_surface = self.surface_failures <= MAX_SURFACE_RETRIES;
		let message = msg!("screen.show", error);

		self.services.log(LogLevel::Error, &message);
		false
	}

	/// 最新の画面が見えていることを、開発サーバーに知らせる。
	fn presented(&self) {
		#[cfg(feature = "development")]
		if let Some(link) = &self.link {
			link.presented();
		}
	}

	/// 描画面があり、見えているかを返す。
	fn can_draw(&self) -> bool {
		self.surface.is_some() && self.lifecycle != Lifecycle::Background
	}

	/// メモリの不足に応じて、作り直せるものを捨てる。`level` は `onTrimMemory` の値。
	pub fn trim_memory(&mut self, level: i32) {
		if level < TRIM_MEMORY_RUNNING_LOW {
			return;
		}

		self.renderer.trim();

		if level != TRIM_MEMORY_UI_HIDDEN {
			self.engine.handle(Event::MemoryWarning);
		}
	}

	/// 指、ペン、マウスの操作を伝える。
	pub fn motion(&mut self, motion: &Motion) {
		// 離した知らせが届かないまま新しい操作が始まっても、前の指の動きを残さない。
		if motion.action == ACTION_DOWN {
			self.touches.clear();
		}

		for event in self.pointers.translate(motion) {
			if event.phase == PointerPhase::Down && std::mem::take(&mut self.taking) {
				self.engine.take_control_press(event);
			} else {
				self.engine.handle(Event::Pointer(event));
			}

			// 利用者がキーボードだけを閉じていた場合に、触れると出し直す。
			self.show_keyboard |= self.track_tap(&event);
		}
	}

	/// OS の部品に `start` で触れて `now` まで動いた指を、後ろの操作に使うかを返す。使うなら、次に
	/// 触れ始める指は部品を押さない。描画面にほかの指が触れている間は、部品に任せる。
	pub fn take_control(&mut self, start: Point, now: Point) -> bool {
		self.taking = !self.pointers.is_touching() && self.engine.control_yields(start, now);
		self.taking
	}

	/// 指かペンで触れてほとんど動かさずに離したときだけ `true` を返す。スクロールと区別するため、
	/// ほかの指が動いている間も `false` にする。
	fn track_tap(&mut self, event: &PointerEvent) -> bool {
		if event.kind == PointerKind::Mouse {
			return false;
		}

		let index = self.touches.iter().position(|touch| touch.id == event.id);

		match (event.phase, index) {
			(PointerPhase::Move, Some(index)) => {
				let touch = &mut self.touches[index];
				let (x, y) = touch.start;

				touch.moved |= (event.x - x).hypot(event.y - y) > TAP_SLOP;
			}
			(PointerPhase::Up, Some(index)) => {
				let moved = self.touches.iter().any(|touch| touch.moved);

				self.touches.remove(index);

				return !moved;
			}
			(PointerPhase::Down, index) => {
				if let Some(index) = index {
					self.touches.remove(index);
				}

				self.touches.push(Touch {
					id: event.id,
					start: (event.x, event.y),
					moved: false,
				});
			}
			(PointerPhase::Cancel, Some(index)) => {
				self.touches.remove(index);
			}
			_ => {}
		}

		false
	}

	/// ホイールの回転を伝える。
	pub fn wheel(&mut self, event: WheelEvent) -> bool {
		self.engine.handle(Event::Wheel(event))
	}

	/// 物理キーを伝え、使ったかを返す。`unicode` は、そのキーが入力する文字か 0。
	pub fn key(&mut self, event: KeyEvent, unicode: i32) -> bool {
		let (down, modifiers) = (event.down, event.modifiers);
		let is_multiline = self.is_multiline();
		// 1行の欄の改行キーは、これまでどおり編集に使わず、OS に返す。
		let command = keys::edit_command(&event)
			.filter(|command| is_multiline || *command != EditCommand::InsertNewline);

		if self.engine.handle(Event::Key(event)) {
			return true;
		}

		let state = self.text_state_of_engine();

		if state.is_none() {
			// 入力欄の外では、表示した文字のコピーと全選択だけを行う。
			let command = command.filter(|command| {
				down && matches!(command, EditCommand::Copy | EditCommand::SelectAll)
			});

			return command.is_some_and(|command| self.edit(command));
		}

		let character = u32::try_from(unicode).ok().and_then(char::from_u32);
		let character = character.filter(|c| !c.is_control());
		let typed = character.filter(|_| !modifiers.ctrl && !modifiers.meta);

		if !down {
			return command.is_some() || typed.is_some();
		}

		// IME は、ここまでの処理が変えた文字をまだ知らない。
		self.restart_input |= self.known_text != state;

		if let Some(command) = command {
			return self.edit(command);
		}

		let Some(character) = typed else {
			return false;
		};

		self.ime
			.commit(&mut self.engine, character.encode_utf8(&mut [0; 4]), 1);
		self.sync_known_text();
		true
	}

	/// 編集の命令を行う。編集中の欄がなければ `false`。
	pub fn edit(&mut self, command: EditCommand) -> bool {
		self.ime.reset();
		let edited = self.engine.edit(command);

		self.sync_known_text();
		edited
	}

	/// 戻る操作を伝え、アプリが使ったかを返す。使わなければ、アプリを背面へ回す。
	pub fn go_back(&mut self) -> bool {
		self.engine.go_back()
	}

	/// アプリを開いたリンクを伝える。開いてよいかはアプリが調べる。
	pub fn open_link(&mut self, url: &str) {
		self.engine.open_link(url);
	}

	/// 利用者が押した通知を伝える。空の文字列は、値がないことを表す。
	pub fn open_notification(&mut self, id: &str, link: &str) {
		let value = |text: &str| (!text.is_empty()).then(|| text.to_owned());

		self.engine
			.open_notification(value(id).as_deref(), value(link).as_deref());
	}

	/// 複数行の欄を編集しているかを返す。
	fn is_multiline(&self) -> bool {
		self.input.as_ref().is_some_and(|input| input.multiline)
	}

	/// 画面のキーボードの実行キーか改行キーを伝える。アプリが使わなければ、複数行の欄では改行する。
	pub fn enter(&mut self) {
		let used = self.engine.handle(Event::Key(keys::enter(true)));

		if !used && self.is_multiline() {
			self.edit(EditCommand::InsertNewline);
		}

		self.engine.handle(Event::Key(keys::enter(false)));
	}

	/// IME の操作を行う。変わった範囲だけを IME に返す。
	pub fn ime<R>(&mut self, action: impl FnOnce(&mut ImeSession, &mut AndroidEngine) -> R) -> R {
		let result = action(&mut self.ime, &mut self.engine);

		self.sync_known_text();
		result
	}

	/// 編集中の欄の文字と範囲を返す。覚えてある、変換中に戻した範囲も含む。
	pub fn text_state(&self) -> Option<(String, [i32; 4])> {
		let state = self.engine.text_input_state()?;

		Some((state.text, self.ime.report(&self.engine)))
	}

	/// Java の読み上げ機能からの要求時だけ一覧を生成する。非公開の値は共通側で取り除く。
	pub fn accessibility(&self) -> String {
		ruvo_engine::encode_semantics(&self.engine.semantics()).unwrap_or_else(|error| {
			self.services
				.log(LogLevel::Error, &msg!("a11y.build", error));
			"[]".to_owned()
		})
	}

	/// 失敗時は座標を扱わない。成功時もホストの数値を検査してから受け付ける。
	#[cfg(feature = "location")]
	pub(crate) fn location_result(
		&mut self,
		token: i64,
		code: i32,
		latitude: f64,
		longitude: f64,
		accuracy: f64,
		timestamp: i64,
	) {
		use ruvo_platform::{DeviceError, LocationFix};

		if token <= 0 {
			return;
		}

		let result = match code {
			0 => LocationFix::new(latitude, longitude, accuracy, timestamp),
			1 => Err(DeviceError::Cancelled),
			2 => Err(DeviceError::Denied),
			3 => Err(DeviceError::Unavailable),
			4 => Err(DeviceError::Timeout),
			_ => Err(DeviceError::Io),
		};

		self.engine.complete_location(token as u64, result);
	}

	/// 通信、機密情報、生体認証、共有の結果を Engine に返す。
	#[cfg(feature = "services")]
	pub(crate) fn service_result(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::ServiceReply, ruvo_platform::DeviceError>,
	) {
		self.engine.complete_service(token, result);
	}

	/// アプリのネイティブコードが続けて送る値を Engine に渡す。
	#[cfg(feature = "native")]
	pub(crate) fn native_event(&mut self, module: &str, name: &str, data: &str) {
		self.engine.native_event(module, name, data);
	}

	/// 再生の変化を、番号を確かめてから Engine に渡す。知らない種類は捨てる。
	#[cfg(feature = "media")]
	pub(crate) fn media_event(&mut self, id: i64, kind: i32, value: f64, width: i32, height: i32) {
		let size = u32::try_from(width).ok().zip(u32::try_from(height).ok());
		let event = u32::try_from(kind)
			.ok()
			.zip(size)
			.and_then(|(kind, (width, height))| {
				ruvo_platform::MediaEvent::decode(kind, value, width, height)
			});

		if let (Ok(id), Some(event)) = (u64::try_from(id), event) {
			self.engine.media_event(id, event);
		}
	}

	/// インラインで渡された画素だけを受け取る。元のファイルやカメラの URI は扱わない。
	#[cfg(feature = "camera")]
	pub(crate) fn capture_result(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::CameraFrame, ruvo_platform::DeviceError>,
	) {
		self.engine.complete_capture(token, result);
	}

	/// 予約の一覧を読み、期限切れの要求や型が異なる応答を混ぜない。
	#[cfg(feature = "notifications")]
	pub(crate) fn scheduled_notifications(&mut self, token: i64, items: &str) {
		let result = serde_json::from_str(items)
			.map(ruvo_platform::NotificationOutcome::Scheduled)
			.map_err(|_| ruvo_platform::DeviceError::Io);

		if token > 0 {
			self.engine.complete_notification(token as u64, result);
		}
	}

	/// LocalNotifications と共通の番号だけを結果に変換し、OS の文面は返さない。
	#[cfg(feature = "notifications")]
	pub(crate) fn notification_result(&mut self, token: i64, code: i32) {
		use ruvo_platform::{DeviceError, NotificationOutcome::*};
		let result = match code {
			0 => Ok(Prompt),
			1 => Ok(Granted),
			2 => Ok(Denied),
			3 => Ok(Posted),
			4 => Err(DeviceError::Unavailable),
			5 => Err(DeviceError::Busy),
			_ => Err(DeviceError::Io),
		};

		if token > 0 {
			self.engine.complete_notification(token as u64, result);
		}
	}

	/// 支援技術から、ボタンを押すか入力欄の編集を始める。閉じたキーボードも出し直す。
	pub fn activate(&mut self, node: u64) -> bool {
		let activated = self.engine.accessibility_activate(node);

		// ボタンなら編集が終わるので、この依頼は使われない。
		self.show_keyboard |= activated;

		activated
	}

	/// 支援技術が文字を設定する前に、入力欄の編集を始める。キーボードは出し直さない。
	pub fn start_editing(&mut self, node: u64) -> bool {
		self.engine.accessibility_activate(node)
	}

	/// 入力欄の外で選んだ文字の両端を、物理ピクセルで返す。
	pub fn text_selection(&self) -> Option<[f32; 8]> {
		let selection = self.text_selection?;
		let [start, end] = [selection.start, selection.end]
			.map(|rect| [rect.x, rect.y, rect.width, rect.height].map(|v| v * self.viewport.scale));

		Some([
			start[0], start[1], start[2], start[3], end[0], end[1], end[2], end[3],
		])
	}

	/// 編集中の欄のキャレットを、物理ピクセルで返す。編集中でなければ `None`。
	pub fn caret(&self) -> Option<[f32; 4]> {
		let caret = self.input.as_ref()?.caret;

		Some([caret.x, caret.y, caret.width, caret.height].map(|v| v * self.viewport.scale))
	}

	/// 選択範囲のつまみを動かし始める。
	pub fn hold_selection(&mut self, end: SelectionEnd) {
		self.engine.hold_selection(end);
		self.dirty = true;
	}

	/// つまみを、物理ピクセルの位置に最も近い文字まで動かす。
	pub fn extend_selection(&mut self, x: f32, y: f32) {
		let scale = self.viewport.scale;

		if x.is_finite() && y.is_finite() {
			self.engine.extend_selection(Point {
				x: x / scale,
				y: y / scale,
			});
			self.dirty = true;
		}
	}

	/// 入力欄の外の選択をやめる。
	pub fn clear_selection(&mut self) {
		self.engine.clear_selection();
		self.dirty = true;
	}

	/// 支援技術からスライダーを1段階だけ動かし、アプリが受け取ったかを返す。
	pub fn adjust(&mut self, node: u64, increase: bool) -> bool {
		self.engine.accessibility_adjust(node, increase)
	}

	/// 支援技術から要素を開くか閉じ、変えられたかを返す。
	pub fn expand(&mut self, node: u64, open: bool) -> bool {
		self.engine.accessibility_expand(node, open)
	}

	/// アプリが用意した支援技術の操作を伝え、受け取ったかを返す。
	pub fn accessibility_action(&mut self, node: u64, name: &str) -> bool {
		self.engine.accessibility_action(node, name)
	}

	/// 警告かメニューへの答えをアプリに伝える。
	pub fn answer_dialog(&mut self, id: u32, button: Option<usize>, text: String) {
		self.engine
			.answer_dialog(id, ruvo_platform::DialogAnswer { button, text });
	}

	/// 重ねた部品の操作をアプリに伝える。
	pub fn control_event(&mut self, node: u64, event: ruvo_platform::ControlEvent) {
		self.engine.control_event(node, event);
	}

	/// 重ねた部品が、文字の入力を受け始めたか、受け終えたことを Engine に伝える。
	pub fn control_focus(&mut self, node: u64, focused: bool) {
		self.engine.control_focus(node, focused);
	}

	/// 画面の代わりに表示する説明を返す。
	pub fn status(&self) -> Option<&str> {
		self.status.as_deref()
	}

	/// 説明を変える。
	fn set_status(&mut self, status: Option<String>) {
		self.status_changed |= self.status != status;
		self.status = status;
	}

	/// 今の文字を、IME が知っているものとして覚える。
	fn sync_known_text(&mut self) {
		self.known_text = self.text_state_of_engine();
	}

	/// Engine が持つ文字と範囲を、このクレートの型で返す。
	fn text_state_of_engine(&self) -> Option<TextState> {
		crate::text::TextEditor::state(&self.engine)
	}

	/// 読み込んだ画像を描画に渡し、大きさを Engine に知らせる。
	fn load_images(&mut self) {
		let mut requests = self.requests.borrow_mut();
		let images = std::mem::take(&mut requests.images);
		let released = std::mem::take(&mut requests.released);

		drop(requests);

		for (id, result) in images.install(&mut self.renderer, || msg!("image.pixels").to_owned()) {
			self.engine.handle(Event::ImageLoaded { id, result });
		}

		for id in released {
			self.renderer.remove_image(id);
		}

		// 知らせを受けたアプリが別の画像を頼んだら、次の画面更新で続きを行う。
		let mut requests = self.requests.borrow_mut();

		requests.frame |= !requests.images.is_empty();
	}

	/// ここまでの処理で、Java 側に頼むことになったものを取り出す。
	pub fn take_output(&mut self) -> Output {
		self.load_images();
		// エラーは OS の警告で出す。借用は Engine を呼ぶ前に終える。
		let update = self.requests.borrow_mut().update.take();
		let update = self.engine.present_diagnostic(update);
		self.requests.borrow_mut().update = update;
		let mut requests = self.requests.take();

		if let Some(result) = requests.update {
			self.set_status(result.err());
		}

		self.requests.borrow_mut().images = std::mem::take(&mut requests.images);
		self.dirty |= requests.frame;
		let now = self.engine.platform_mut().now();
		let wake = requests
			.wake
			// 早く起こすと何も起きないまま同じ依頼が続くので、切り上げる。
			.map(|time| time.map(|time| (time - now).max(0.0).ceil() as u32));
		let mut output = Output {
			frame: self.dirty && self.can_draw(),
			wake,
			status: std::mem::take(&mut self.status_changed),
			recreate_surface: std::mem::take(&mut self.recreate_surface),
			..Output::default()
		};

		if let Some(selection) = requests.text_selection {
			self.text_selection = selection;
			output.text_selection = true;
		}

		self.text_output(requests.text_input, requests.text_changed, &mut output);
		output
	}

	/// 編集中の欄について、IME に伝えることをまとめる。
	fn text_output(
		&mut self,
		input: Option<Option<TextInput>>,
		changed: bool,
		output: &mut Output,
	) {
		let kind = |input: &TextInput| (input.kind, input.secure, input.multiline, input.hints);
		let field = self.engine.focused_input().map_or(0, field_number);

		if let Some(input) = input {
			// キャレットが動いただけでは、キーボードを作り直さない。同じ種類でも別の欄なら伝える。
			if self.input.as_ref().map(kind) != input.as_ref().map(kind) || field != self.field {
				output.input = Some(input);
			}

			self.input = input;
		} else if field != self.field && self.input.is_some() {
			output.input = Some(self.input);
		}

		if self.input.is_none() {
			self.field = 0;
		} else {
			self.field = field;
		}

		output.field = self.field;

		let show = std::mem::take(&mut self.show_keyboard);
		let restart = std::mem::take(&mut self.restart_input);

		if self.input.is_none() {
			self.ime.reset();
			self.known_text = None;
			self.known_selection = [-1; 4];
			return;
		}

		output.show_keyboard = show && output.input.is_none();
		let state = self.text_state_of_engine();
		// アプリが入力された値をそのまま書き戻したときも通知が来るが、変換は続いている。
		// 違う値に変えたときは、Engine が変換を終わらせている。
		let changed = changed
			&& state
				.as_ref()
				.is_some_and(|state| state.composing.is_none());

		if restart || changed || state != self.known_text || output.input.is_some() {
			// アプリが値を変えたか、別の欄に移った。
			self.ime.reset();
			self.known_text = state;
			output.restart_input = true;
		}

		let selection = self.ime.report(&self.engine);

		if selection != self.known_selection || output.restart_input {
			self.known_selection = selection;
			output.selection = Some(selection);
		}
	}
}

impl crate::text::TextEditor for AndroidEngine {
	/// 編集中の欄の状態を返す。
	fn state(&self) -> Option<TextState> {
		let state = self.text_input_state()?;

		Some(TextState {
			text: state.text,
			selection: state.selection,
			composing: state.composing,
		})
	}

	/// 範囲を置き換える。
	fn replace_text(&mut self, range: Option<std::ops::Range<usize>>, text: &str) {
		Engine::replace_text(self, range, text);
	}

	/// 変換中の文字を置き換える。
	fn set_composing(&mut self, text: &str, selection: std::ops::Range<usize>) {
		Engine::set_composing(self, text, selection);
	}

	/// 変換を確定する。
	fn finish_composing(&mut self) {
		Engine::finish_composing(self);
	}

	/// 選択範囲を変える。
	fn set_selection(&mut self, range: std::ops::Range<usize>) {
		Engine::set_selection(self, range);
	}
}

/// 要素の番号を、自動入力の欄の番号に直す。0 は「欄なし」に使うため、1 以上にする。
fn field_number(id: ruvo_platform::NodeId) -> i32 {
	i32::try_from(id % i32::MAX as u64).unwrap_or(0) + 1
}
