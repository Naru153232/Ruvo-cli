//! 共通Engineの入口。ホストから更新とイベントを受け取り、画面を返す。

mod host_events;
mod requests;
mod updates;

use std::collections::HashMap;
use std::rc::Rc;

use ruvo_platform::{
	Event, JsEngine, Lifecycle, LogLevel, NodeId, Platform, Scene, ScriptError, TextSystem, Time,
	Viewport,
};
use ruvo_protocol::{EngineError, EngineMessage};
use serde_json::{Value, json};

use crate::commands::Command;
use crate::css::cascade::StyleSet;
use crate::css::style::TextScale;
use crate::device::Gesture;
use crate::input::Input;
use crate::layout::layout;
use crate::measure::{self, Measures};
use crate::overflow;
use crate::paint::stacking::Stacking;
use crate::paint::{Painter, paint};
use crate::restyle::{Restyler, mark_resized_containers};
use crate::script::{self, Response, Scripts};
use crate::selection::selected_ranges;
use crate::sticky;
use crate::tree::Tree;

/// Promiseの処理が互いを呼び続けても、画面を止めないための上限。
const MAX_DRAINS: usize = 16;
/// 入れ子のコンテナのために、配置をやり直す回数の上限。
const MAX_CONTAINER_PASSES: usize = 4;

/// 設定のないアプリが暗号化しない宛先を使ったときの記録。
pub(crate) const HTTP_REFUSED: &str =
	"http:// and ws:// are blocked. Set allowHttp: true in ruvo.config.ts to use them";

/// OSから受け取るリンクの上限。Routerが扱うパスの上限に、接頭辞の分を加える。
pub(crate) const LINK_BYTES: usize = 8 * 1024;

/// 自分で通信する OS の部品に、設定で `http://` を許したことを伝える。
///
/// 部品の値はアプリが作るので、許す印は値の外側に Engine が付ける。印がなければ部品は断る。
fn permit_http(overlays: &mut [ruvo_platform::Overlay]) {
	for overlay in overlays {
		if let ruvo_platform::OverlayContent::Native { module, data, .. } = &mut overlay.content
			&& matches!(module.as_str(), "webView" | "pdf")
			&& data.starts_with("{\"")
		{
			data.insert_str(1, "\"allowHttp\":true,");
		}
	}
}

/// アプリ1つ分のEngine。1つのスレッドだけで使う。
pub struct Engine<P, J, T> {
	pub(crate) platform: P,
	js: J,
	pub(crate) text: T,
	pub(crate) viewport: Viewport,
	pub(crate) tree: Tree,
	pub(crate) styles: StyleSet,
	/// 評価に失敗した更新の CSS。次の差分に載らない場合も、修正成功時に反映する。
	pending_styles: updates::PendingStyles,
	scripts: Scripts,
	scene: Scene,
	/// ホストに渡してある、描画面の上に重ねる表示。
	pub(crate) overlays: Vec<ruvo_platform::Overlay>,
	/// ほかのものに隠れているので、Ruvo が描いている操作部品。
	covered: std::collections::BTreeSet<NodeId>,
	/// OS の部品のうち、色を変えられる種類と見せ方。
	tintable: Rc<[(ruvo_platform::ControlKind, &'static str)]>,
	/// 開発時のエラーの警告で最後に出した内容。
	pub(crate) diagnostic: Option<String>,
	/// 操作部品が動いたので、値が同じでもホストに渡し直すか。
	controls_moved: bool,
	/// OS のガラスより手前に描く命令。ガラスがなければ空。
	top: Scene,
	/// 手前の面に分けた動いている画面。
	front: Option<ruvo_platform::Front>,
	pub(crate) input: Input,
	/// 行の大きさの通知。
	pub(crate) measures: Measures,
	/// アプリに知らせる画像の読み込みの結果。番号と、成功なら大きさ。
	pub(crate) image_results: Vec<(u64, Option<ruvo_platform::Size>)>,
	/// 描き直しが必要か。
	pub(crate) dirty: bool,
	/// 前に [`Self::take_scrolled`] を呼んでから、要素をスクロールしたか。
	pub(crate) scrolled: bool,
	/// ホストの標準のスクロールに任せている要素。
	pub(crate) native: Option<NodeId>,
	background: bool,
	/// JSのタイマーの時刻と、描く前に呼ぶ処理の有無。
	js_wake: Option<Time>,
	js_frame: bool,
	/// ホストに頼んである時刻。
	requested_wake: Option<Time>,
	/// ストレージに未完了の要求があるときだけ結果を確認する時刻。
	storage_wake: Option<Time>,
	/// OS の通知許可と投稿はタイマーを使わず、ホストの完了通知で再開する。
	notifications: crate::notifications::Notifications,
	/// 前面で一件だけ受け付ける位置の取得。
	location: crate::location::Location,
	/// 通信、機密情報、本人確認と共有の結果待ち。
	services: crate::service::Services,
	pub(crate) remote_images: crate::remote_image::RemoteImages,
	/// 開いている音声と動画。
	media: crate::media::Media,
	/// 標準カメラの保留中の操作と、明示的に受け取った最後のプレビュー。
	pub(crate) camera: crate::camera::Camera,
	/// 文字の配置に使うフォントの素材。
	pub(crate) font_assets: crate::fonts::FontAssets,
	/// 受け取った画像ファイルの中身。
	pub(crate) assets: HashMap<String, ruvo_platform::AssetBytes>,
	/// 同じ素材を表示中の要素と背景だけで SVG の展開結果を共有する。
	pub(crate) file_vectors: HashMap<String, (bool, std::rc::Weak<ruvo_platform::VectorImage>)>,
	pub(crate) next_image: u64,
	pub(crate) commands: Vec<(NodeId, Command)>,
	/// 開いている重ねた部品と、開く前のフォーカス。
	pub(crate) modal_stack: Vec<(NodeId, Option<NodeId>)>,
	/// `svg` 要素の文書と、それを読んだ結果。
	pub(crate) svg_cache: HashMap<String, Rc<ruvo_platform::VectorImage>>,
	pub(crate) log_limit: crate::log::LogLimit,
}

/// SDK が部品を探す名前。見せ方があるときは `date:graphical` のようにつなぐ。
fn control_key(control: &ruvo_platform::ControlSupport) -> String {
	if control.variant.is_empty() {
		control.kind.name().to_owned()
	} else {
		format!("{}:{}", control.kind.name(), control.variant)
	}
}

/// 配布版に同梱したスタイルと素材を読む。画面を作る前に、別のスレッドで呼んでもよい。
pub fn read_resources(data: &[u8]) -> Result<ruvo_protocol::Resources, ScriptError> {
	ruvo_protocol::Resources::unpack(data).map_err(|error| ScriptError {
		message: format!("Cannot open resources.json. {error}"),
		..Default::default()
	})
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 空の画面で始める。JSエンジンが動かないときだけ失敗する。
	pub fn new(platform: P, mut js: J, text: T, viewport: Viewport) -> Result<Self, ScriptError> {
		script::start(&mut js)?;
		Ok(Self::initialize(platform, js, text, viewport))
	}

	/// ネイティブアプリに同梱した JS とスタイル・素材を読み込む。受信したコードは扱わない。
	pub fn from_files(
		platform: P,
		mut js: J,
		text: T,
		viewport: Viewport,
		script: &str,
		data: &[u8],
	) -> Result<Self, ScriptError> {
		let resources = read_resources(data)?;

		js.eval("application.js", script)?;
		Self::from_package(platform, js, text, viewport, resources)
	}

	/// ビルド時に確定したモジュールを一度だけ起動する。配布ホストからソースを受け取らない。
	pub fn from_package(
		platform: P,
		js: J,
		text: T,
		viewport: Viewport,
		resources: ruvo_protocol::Resources,
	) -> Result<Self, ScriptError> {
		let mut engine = Self::initialize(platform, js, text, viewport);

		engine.set_allow_http(resources.allow_http);
		engine.apply_assets(resources.assets, &[], false);
		engine.apply_styles(Some(resources.styles), &[]);

		// 配布版に再送はない。比較専用のバイト列とパスは残さず、書体だけをホストに委ねる。
		// `@font-face` があれば、画面の条件が変わったときに登録し直すので残す。
		if !engine.styles.has_font_faces() {
			engine.font_assets = Default::default();
		}

		script::prepare(&mut engine.js)?;
		let started = engine.js.call("start", "")?;

		if let Some(error) = engine.collect(false).into_iter().next() {
			return Err(error);
		}

		if started != "true" {
			return Err(ScriptError {
				message: "The app failed to start".to_owned(),
				..Default::default()
			});
		}

		engine.settle();
		Ok(engine)
	}

	/// JS の受け口を用意した後、最初のアプリ評価よりも先に画面の寸法を伝える。
	fn initialize(platform: P, js: J, text: T, viewport: Viewport) -> Self {
		let mut engine = Self {
			platform,
			js,
			text,
			viewport,
			tree: Tree::default(),
			styles: StyleSet::default(),
			pending_styles: updates::PendingStyles::default(),
			scripts: Scripts::default(),
			scene: Scene::default(),
			overlays: Vec::new(),
			covered: Default::default(),
			tintable: Vec::new().into(),
			diagnostic: None,
			controls_moved: false,
			top: Scene::default(),
			front: None,
			input: Input::default(),
			measures: Default::default(),
			image_results: Default::default(),
			dirty: true,
			scrolled: false,
			native: None,
			background: false,
			js_wake: None,
			js_frame: false,
			requested_wake: None,
			storage_wake: None,
			notifications: Default::default(),
			location: Default::default(),
			services: Default::default(),
			remote_images: Default::default(),
			media: Default::default(),
			camera: Default::default(),
			font_assets: Default::default(),
			assets: HashMap::new(),
			file_vectors: HashMap::new(),
			next_image: 1,
			commands: Vec::new(),
			modal_stack: Vec::new(),
			svg_cache: HashMap::new(),
			log_limit: Default::default(),
		};
		let (storage, files) = engine.platform.storage().map_or((false, false), |s| {
			(s.supports_settings(), s.supports_files())
		});
		let support = engine.platform.device_support();
		let screen = engine.platform.screen_support();
		let services = engine.platform.service_support();
		let media = engine.platform.media_support();
		let dialogs = engine.platform.dialog_support();
		let host = json!({
			"name": engine.platform.name(), "locale": engine.platform.locale(), "storage": storage, "files": files,
			"clipboardWrite": support.clipboard_write, "haptics": support.haptics,
			"notifications": engine.platform.supports_notifications(),
			"location": engine.platform.supports_location(),
			"camera": engine.platform.supports_camera(),
			"screen": {
				"statusBar": screen.status_bar, "orientation": screen.orientation,
				"keepAwake": screen.keep_awake,
			},
			"window": engine.platform.supports_window(),
			"menu": engine.platform.supports_menu(),
			"dialogs": {
				"alert": dialogs.alert, "sheet": dialogs.sheet, "menu": dialogs.menu,
				"date": dialogs.date, "time": dialogs.time, "steps": dialogs.steps,
				"color": dialogs.color,
				"maxButtons": crate::dialog::MAX_BUTTONS,
				"maxTextBytes": crate::dialog::MAX_TEXT,
			},
			"openUrl": engine.platform.supports_open_url(),
			"network": services.network, "websocket": services.websocket, "secrets": services.secrets,
			"biometrics": services.biometrics, "share": services.share,
			"picker": services.picker, "clipboardRead": services.clipboard,
			"audio": media.audio, "video": media.video,
			"widgets": engine.platform.supports_widgets(),
			"native": services.native,
			"controls": engine.platform.controls().iter().map(|control| (control_key(control), json!({
				"width": control.width, "height": control.height, "options": control.options,
			}))).collect::<serde_json::Map<_, _>>(),
		});

		engine.tintable = (engine.platform.controls().iter())
			.filter(|control| control.options.contains(&"tint"))
			.map(|control| (control.kind, control.variant))
			.collect();
		engine.styles.set_platform(engine.platform.name());
		engine.emit(0, "hostInfo", host);
		engine.emit(0, "viewport", viewport_payload(&viewport));
		engine.settle();
		engine
	}

	/// ホストが渡した値を変更できる形で返す。
	pub fn platform_mut(&mut self) -> &mut P {
		&mut self.platform
	}

	/// 書体を加え、名前を返す。
	pub fn register_font(&mut self, bytes: Vec<u8>) -> Result<Vec<String>, String> {
		let names = self.text.register_font(bytes)?;

		self.invalidate_fonts();
		self.settle();
		Ok(names)
	}

	/// イベントを処理し、画面かアプリが使ったかを返す。
	pub fn handle(&mut self, event: Event) -> bool {
		let handled = match event {
			Event::Viewport(viewport) => self.set_viewport(viewport),
			Event::Pointer(pointer) => self.pointer(pointer),
			Event::Wheel(wheel) => self.wheel(wheel),
			Event::WheelPhase(phase) => {
				self.wheel_phase(phase);
				true
			}
			Event::Gesture(gesture) => self.trackpad_gesture(gesture),
			Event::Key(key) => self.key(&key),
			Event::WindowFocus(focused) => self.window_focus(focused),
			Event::Lifecycle(state) => self.lifecycle(state),
			Event::MemoryWarning => {
				self.emit(0, "memorywarning", Value::Null);
				self.release_caches();
				self.text.trim();
				self.js.collect_garbage();
				true
			}
			Event::Wake => {
				self.wake();
				true
			}
			Event::ImageLoaded { id, result } => self.image_loaded(id, result),
		};

		self.settle();
		handled
	}

	/// 作り直せるものを捨てる。画面に見せているものは残す。
	fn release_caches(&mut self) {
		self.remote_images.forget();
		// 表示中の `svg` 要素が使っている結果だけを残す。
		self.svg_cache
			.retain(|_, image| Rc::strong_count(image) > 1);
		self.svg_cache.shrink_to_fit();
		self.file_vectors
			.retain(|_, (_, image)| image.strong_count() != 0);
		self.file_vectors.shrink_to_fit();
		self.scene.commands.shrink_to_fit();
		self.tree.release_spare_memory();
		self.image_results.shrink_to_fit();
		self.commands.shrink_to_fit();
	}

	/// 画面の大きさなどを変える。
	fn set_viewport(&mut self, viewport: Viewport) -> bool {
		if self.viewport == viewport {
			return true;
		}

		self.viewport = viewport;
		self.sync_font_faces();
		self.tree.needs_layout = true;
		self.restyle_all();
		self.emit(0, "viewport", viewport_payload(&viewport));
		self.input.reveal_focus = true;
		self.input.reveal_caret = true;
		true
	}

	/// 前面と背面の切り替えを伝える。
	fn lifecycle(&mut self, state: Lifecycle) -> bool {
		if state != Lifecycle::Active {
			self.cancel_pointers();
		}

		let background = state == Lifecycle::Background;

		if background != self.background {
			self.background = background;

			if background && let Err(error) = self.location.pause(&mut self.platform, &mut self.js)
			{
				self.report(&error, None);
			}

			self.media.set_background(&mut self.platform, background);

			let kind = if background { "pause" } else { "resume" };

			self.emit(0, kind, Value::Null);
			self.dirty = true;
		}

		true
	}

	/// 頼んでいた時刻の処理をする。
	fn wake(&mut self) {
		self.requested_wake = None;
		let now = self.platform.now();

		if self.js_wake.is_some_and(|at| at <= now) && !self.background {
			self.run_script("tick", now);
		}

		if !self.background && self.storage_wake.is_some_and(|at| at <= now) {
			self.storage_wake = None;

			if let Err(error) = crate::storage::poll(&mut self.platform, &mut self.js) {
				self.report(&error, None);
			}
		}

		self.input_wake(now);
		self.collect_and_report(false);
	}

	/// JSの処理を動かす。
	fn run_script(&mut self, function: &str, now: Time) {
		if let Err(error) = script::advance(&mut self.js, function, now) {
			self.report(&error, None);
		}
	}

	/// JSへイベントを渡し、アプリが処理したかを返す。
	pub(crate) fn emit(&mut self, id: NodeId, kind: &str, payload: Value) -> bool {
		self.deliver(id, kind, payload) == Response::Prevented
	}

	/// JSへイベントを渡し、アプリの反応を返す。
	pub(crate) fn deliver(&mut self, id: NodeId, kind: &str, payload: Value) -> Response {
		let now = self.platform.now();
		let response = match script::dispatch(&mut self.js, now, id, kind, &payload) {
			Ok(response) => response,
			Err(error) => {
				self.report(&error, None);
				Response::Ignored
			}
		};
		let is_press = id != 0
			&& matches!(
				kind,
				"click" | "longpress" | "contextmenu" | "control" | "menuclose"
			)
			|| matches!(kind, "menu" | "dialog");
		let pressed = is_press && !self.background;

		self.collect_and_report(pressed);
		response
	}

	/// JSの結果を反映し、例外を報告する。
	fn collect_and_report(&mut self, pressed: bool) {
		for error in self.collect(pressed) {
			self.report(&error, None);
		}
	}

	/// JSがためた画面の変更と記録を反映し、例外を返す。
	fn collect(&mut self, pressed: bool) -> Vec<ScriptError> {
		let mut errors = Vec::new();
		let mut gesture = Gesture::new(pressed);

		for _ in 0..MAX_DRAINS {
			let (output, failures) = match self.scripts.drain(&mut self.js) {
				Ok(result) => result,
				Err(error) => {
					errors.push(error);
					break;
				}
			};

			(self.js_wake, self.js_frame) = (output.wake, output.frame);
			let idle = output.ops.is_empty() && output.logs.is_empty() && failures.is_empty();

			errors.extend(failures);

			for (level, message) in output.logs {
				if output.is_shown {
					self.forward_log(log_level(&level), &message);
				} else {
					self.log(log_level(&level), &message);
				}
			}

			if self.tree.nodes.is_empty() {
				self.tree.nodes.reserve(script::initial_nodes(&output.ops));
			}

			for op in output.ops {
				self.apply_op(&op, &mut gesture);
			}

			if idle {
				break;
			}
		}

		errors
	}

	/// 画面の変更を1つ反映する。知らない番号や形は無視する。
	fn apply_op(&mut self, op: &[Value], gesture: &mut Gesture) {
		let text = |index: usize| op.get(index).and_then(Value::as_str);
		let id = |index: usize| op.get(index).and_then(Value::as_u64);
		let (Some(kind), Some(target)) = (text(0), id(1)) else {
			return;
		};

		if self.accept_request(kind, target, &op[2..], gesture) {
			return;
		}

		self.dirty = true;

		match (kind, text(2)) {
			("create", Some(tag)) => self.tree.create(target, tag),
			("text", Some(value)) => self.tree.create_text(target, value),
			("setText", Some(value)) => self.tree.set_text(target, value),
			("prop", Some(name)) => {
				let value = op.get(3).unwrap_or(&Value::Null);
				let focus = self.tree.interaction.focus;
				let edited = name == "value" && focus == Some(target);
				let before = edited.then(|| self.text_input_state()).flatten();

				self.tree.set_prop(target, name, value);

				match name {
					"data-ruvo-content-size" => {
						self.watch_content(target, value.as_bool() == Some(true));
					}
					// 配置が決まってから、`ref` の `scrollTo` と同じように移す。
					"contentOffset" => {
						if let Some((x, y)) = value.as_str().and_then(|text| text.split_once(',')) {
							let read = |text: &str| {
								text.trim().parse::<f32>().ok().filter(|v| v.is_finite())
							};
							let (x, y) = (read(x), read(y));

							self.commands.push((target, Command::ScrollTo(x, y, false)));
						}
					}
					_ => {}
				}

				// 配置が決まってから、`ref` の `focus` と同じ条件で移す。
				if name == "autoFocus" && value.as_bool() == Some(true) {
					self.commands.push((target, Command::Focus));
				}

				if name == "src" {
					self.load_image(target, value.as_str());
				}

				// 入力のたびに同じ値を書き戻すアプリで知らせると、ホストがIMEの変換を中断する。
				if edited && self.text_input_state() != before {
					self.platform.text_input_changed();
				}
			}
			("insert", _) => {
				if let Some(child) = id(2) {
					self.tree.insert(target, child, id(3));
				}
			}
			("remove", _) => {
				self.keep_presses(target);
				self.tree.remove(target);
			}
			("root", _) => self.tree.set_root(target),
			("command", Some(name)) => {
				let number = |index: usize| op.get(index).and_then(Value::as_f64).map(|v| v as f32);
				let flag = |index: usize| op.get(index).and_then(Value::as_bool) == Some(true);
				let command = match name {
					"focus" => Command::Focus,
					"blur" => Command::Blur,
					"scrollTo" => Command::ScrollTo(number(3), number(4), flag(5)),
					"scrollToEnd" => Command::ScrollToEnd(flag(3)),
					"flashScrollIndicators" => Command::FlashScrollIndicators,
					"measure" => match op.get(3).and_then(Value::as_u64) {
						Some(token) => Command::Measure(token),
						None => return,
					},
					_ => return,
				};

				self.commands.push((target, command));
			}
			_ => {}
		}
	}

	/// アプリの例外を、開発サーバーと記録に出す。更新が原因なら `rev` を付ける。
	fn report(&mut self, error: &ScriptError, rev: Option<u64>) {
		let error = EngineError {
			rev,
			message: error.message.clone(),
			module: error.module.clone(),
			line: error.line,
			column: error.column,
			stack: error.stack.clone(),
		};
		let place = error.place();
		let separator = if place.is_empty() { "" } else { ": " };
		let message = format!("{place}{separator}{}{}", error.message, error.stack_text());

		self.platform.log(LogLevel::Error, &message);
		self.platform.send(EngineMessage::Error(error));
	}

	/// 描く必要があるかを返す。背面にいる間は描かない。
	fn needs_frame(&self) -> bool {
		!self.background
			&& (self.dirty
				|| self.js_frame
				|| self.tree.needs_layout
				|| !self.tree.restyle.is_empty()
				|| !self.tree.moving.is_empty()
				|| self.input.scrolling.is_moving()
				|| self.input.auto_scroll.is_some()
				|| self.measures.is_pending()
				|| !self.commands.is_empty())
	}

	/// 処理の終わりに、記録を出し、次に必要な描画と時刻をホストに頼む。
	pub(crate) fn settle(&mut self) {
		for warning in std::mem::take(&mut self.tree.warnings) {
			self.log(LogLevel::Warn, &warning);
		}

		self.sync_pictures();

		for (image, source) in std::mem::take(&mut self.tree.released_images) {
			self.remote_images
				.release(&mut self.platform, &source, image);
			self.platform.release_image(image);
		}

		// 消えた要素の通信をすべて外してから、空いた枠で次の取得を始める。
		self.start_remote_images();
		self.sync_focus();

		if self.needs_frame() {
			self.platform.request_frame();
		}

		let js_wake = self.js_wake.filter(|_| !self.background);

		self.storage_wake = crate::storage::next_wake(&mut self.platform, self.storage_wake);
		let storage_wake = self.storage_wake.filter(|_| !self.background);
		let wakes = [js_wake, self.input.next_wake(), storage_wake];
		let wake = wakes.into_iter().flatten().reduce(f64::min);

		if wake != self.requested_wake {
			self.requested_wake = wake;
			self.platform.wake_at(wake);
		}
	}

	/// 最新の画面を返す。変わったものがなければ前と同じ結果を返す。
	pub fn frame(&mut self) -> &Scene {
		if !self.needs_frame() {
			return &self.scene;
		}

		self.snapshot_frame()
	}

	/// OS に任せる画面の移り変わりを受け取る。`push`、`pop`、`present`、`dismiss` で始まる。
	pub fn take_transition(&mut self) -> Option<String> {
		self.tree.transition.take()
	}

	/// 前に呼んでから要素をスクロールしたかを返し、記録を消す。
	/// 入力欄の中の移動は数えない。ホストは、位置だけが変わる間の重い処理を後に回せる。
	pub fn take_scrolled(&mut self) -> bool {
		std::mem::take(&mut self.scrolled)
	}

	/// 見た目に変化がなくても、次の画面を描き直す。
	pub fn invalidate(&mut self) {
		self.dirty = true;
	}

	/// [`Self::frame`] が最後に返した画面。
	pub fn last_frame(&self) -> &Scene {
		&self.scene
	}

	/// 直前の画面で、手前の面に分けた動いている画面。
	pub fn front(&self) -> Option<&ruvo_platform::Front> {
		self.front.as_ref()
	}

	/// 直前の画面で、OS のガラスより手前の面に描くもの。ガラスがなければ None。
	pub fn glass_layer(&self) -> Option<&Scene> {
		(!self.top.commands.is_empty()).then_some(&self.top)
	}

	/// 支援技術や開発時の明示的な変更を1枚に反映する。
	/// 背面では JS のフレーム処理や慣性スクロールを進めず、次の描画も予約しない。
	pub fn snapshot_frame(&mut self) -> &Scene {
		let now = self.platform.now();

		if !self.background {
			if self.js_frame {
				self.run_script("frame", now);
				self.collect_and_report(false);
			}

			self.advance_scroll(now);
			self.auto_scroll(now);
		}

		self.update_layout(now);
		self.sync_modal();
		self.run_commands();
		self.emit_measures();
		self.emit_image_results();
		self.report_clamped();
		self.report_content_sizes();
		self.after_layout();
		// フォーカスした欄を見せるスクロールや、ホバーの変化をこのフレームに含める。
		self.update_layout(now);

		// 配置の通知を受けたアプリの操作も、古い位置を一度見せずに反映する。
		if !self.commands.is_empty() {
			self.run_commands();
			self.update_layout(now);
		}

		// 前の画面の領域を使い回し、描くたびに確保し直さない。
		let mut commands = std::mem::take(&mut self.scene.commands);

		commands.clear();

		let mut painted = self.paint(now, commands);

		// 隠れ方が変わった操作部品は、OS の部品と Ruvo の絵を入れ替えて描き直す。
		if painted.covered != self.covered {
			self.covered = std::mem::take(&mut painted.covered);

			let mut commands = painted.scene.commands;

			commands.clear();
			painted = self.paint(now, commands);
		}

		let crate::paint::Painted {
			scene,
			overlays,
			top,
			front,
			..
		} = painted;

		self.front = front;

		self.top = Scene {
			size: scene.size,
			scale: scene.scale,
			// 何も描かない所は、下のガラスと描画面が見えるように透かす。
			background: ruvo_platform::Color {
				r: 0.0,
				g: 0.0,
				b: 0.0,
				a: 0.0,
			},
			commands: top,
		};
		self.scene = scene;
		self.update_overlays(overlays);
		self.dirty = false;
		self.settle();
		&self.scene
	}

	/// 今の要素から描画命令を作る。`commands` は使い回す領域。
	fn paint(&mut self, now: Time, commands: Vec<ruvo_platform::Command>) -> crate::paint::Painted {
		paint(self.painter(now, commands))
	}

	/// 描画命令を作り始める状態を用意する。
	pub(crate) fn painter(
		&mut self,
		now: Time,
		commands: Vec<ruvo_platform::Command>,
	) -> Painter<'_> {
		Painter {
			stacking: Stacking::new(&self.tree),
			tree: &self.tree,
			text: &mut self.text,
			viewport: &self.viewport,
			caret_visible: self.input.caret_visible(now),
			bars: &self.input.scrolling.bars,
			selected: selected_ranges(&self.tree),
			commands,
			inline_text: None,
			outlines: Vec::new(),
			overlays: Default::default(),
			native_glass: self.platform.supports_glass(),
			glass: None,
			glass_container: None,
			blend: None,
			layers: Default::default(),
			displaced: 0,
			controls: crate::paint::Controls::new(self.covered.clone(), self.tintable.clone()),
			separates: self.platform.separates_moving(),
			moving: None,
		}
	}

	/// 利用者が OS の操作部品を動かしたことを、要素に伝える。
	///
	/// 値はアプリが決めるので、次の描画で必ずホストに今の値を渡し直す。アプリが値を変えなければ、
	/// 部品は元に戻る。
	pub fn control_event(&mut self, id: NodeId, event: ruvo_platform::ControlEvent) {
		// 動かしている途中で使えなくなっても、始めた操作の終わりは伝える。
		let is_control = self.overlays.iter().any(|overlay| {
			overlay.node == id
				&& matches!(&overlay.content, ruvo_platform::OverlayContent::Control(control)
					if !control.disabled || event == ruvo_platform::ControlEvent::End)
		});

		self.controls_moved = true;
		self.dirty = true;

		if is_control && self.tree.is_shown(id) {
			let payload = match event {
				ruvo_platform::ControlEvent::Start => json!({ "phase": "start" }),
				ruvo_platform::ControlEvent::Change(value) => {
					json!({ "phase": "change", "value": value })
				}
				ruvo_platform::ControlEvent::Text(text) => {
					json!({ "phase": "change", "text": text })
				}
				ruvo_platform::ControlEvent::End => json!({ "phase": "end" }),
			};

			self.emit(id, "control", payload);
		}

		self.settle();
	}

	/// OS の操作部品が、キーボードの入力を受け始めたか、受け終えたことを受け取る。
	///
	/// 始めたら Ruvo の要素のフォーカスを外し、ホストに入力欄の終わりを伝える。編集している間は、
	/// キーボードに隠れない位置へ、Ruvo の入力欄と同じ仕組みでスクロールする。
	/// 部品が別の部品へ入力先を渡すときは、終わりと始まりのどちらを先に呼んでもよい。
	pub fn control_focus(&mut self, id: NodeId, focused: bool) {
		if !focused {
			let left = (self.input.typing_control).take_if(|typing| *typing == id);

			self.input.left_control = left.or(self.input.left_control);
			return;
		}

		self.focus(None, false);

		// `blur` の通知の中で、アプリが別の欄へ移すか、部品を消すことがある。
		if self.tree.interaction.focus.is_none()
			&& self.tree.is_shown(id)
			&& (self.overlays.iter()).any(|overlay| {
				overlay.node == id
					&& matches!(overlay.content, ruvo_platform::OverlayContent::Control(_))
			}) {
			self.input.typing_control = Some(id);
			self.input.left_control = None;
			self.input.reveal_focus = true;
			self.dirty = true;
		}

		self.settle();
	}

	/// 開いている動画の表示だけを残し、前と変わったときだけホストに渡す。
	fn update_overlays(&mut self, mut overlays: Vec<ruvo_platform::Overlay>) {
		if self.services.allow_http {
			permit_http(&mut overlays);
		}

		overlays.retain(|overlay| match &overlay.content {
			ruvo_platform::OverlayContent::Video { media, .. } => self.media.is_video(*media),
			ruvo_platform::OverlayContent::Native { .. }
			| ruvo_platform::OverlayContent::Control(_)
			| ruvo_platform::OverlayContent::Glass { .. } => true,
		});

		if std::mem::take(&mut self.controls_moved) || overlays != self.overlays {
			self.platform.set_overlays(&overlays);
			self.overlays = overlays;
		}
	}

	/// スタイルと配置を最新にする。
	pub(crate) fn update_layout(&mut self, now: Time) {
		// 次の入力の当たり判定が描画より先にスタイルを消費しても、描画の必要性を残す。
		let changed =
			self.tree.needs_layout || !self.tree.restyle.is_empty() || !self.tree.moving.is_empty();

		self.dirty |= changed;
		self.tree.revealed.clear();

		let mut restyler = Restyler {
			tree: &mut self.tree,
			styles: &self.styles,
			viewport: &self.viewport,
			now,
		};

		restyler.run();
		restyler.advance();
		restyler.run();
		self.update_svgs();

		if self.tree.needs_layout {
			let anchors = measure::anchors(&self.tree);
			let pages = crate::scroll::paged(&self.tree);

			layout(&mut self.tree, &mut self.text, &self.viewport);
			self.apply_containers(now);
			overflow::update(&mut self.tree);
			self.restore_anchors(anchors);
			let moved = self.keep_pages(pages);

			self.measures.note_scrolls(moved);
			self.clamp_scroll();
			self.measure_rows();
		} else if changed && overflow::update(&mut self.tree) {
			// 変形が変わると、配置が同じでもスクロールできる範囲が変わる。
			self.clamp_scroll();
		}

		self.draw_svgs();
		sticky::apply(&mut self.tree);
	}

	/// `@container` の結果を反映する。コンテナの大きさが変わった子孫を計算し直し、配置し直す。
	/// 条件が互いに大きさを変え続けても止まるように、回数を限る。
	fn apply_containers(&mut self, now: Time) {
		if !self.styles.has_containers && !self.tree.has_container_units {
			return;
		}

		for _ in 0..MAX_CONTAINER_PASSES {
			if !mark_resized_containers(&mut self.tree) {
				return;
			}

			let mut restyler = Restyler {
				tree: &mut self.tree,
				styles: &self.styles,
				viewport: &self.viewport,
				now,
			};

			restyler.run();

			if self.tree.needs_layout {
				layout(&mut self.tree, &mut self.text, &self.viewport);
			}
		}
	}
}

/// SDKに渡す画面の値を作る。
fn viewport_payload(viewport: &Viewport) -> Value {
	let area = viewport.safe_area;

	json!({
		"width": viewport.width,
		"height": viewport.height,
		"scale": viewport.scale,
		"orientation": if viewport.is_landscape() { "landscape" } else { "portrait" },
		"safeArea": {
			"top": area.top,
			"right": area.right,
			"bottom": area.bottom,
			"left": area.left,
		},
		"keyboardHeight": viewport.keyboard_height,
		"reducedMotion": viewport.reduced_motion,
		"fontScale": TextScale::new(viewport.font_scale).factor(),
		"highContrast": viewport.high_contrast,
		"fold": viewport.fold.map(|fold| json!({
			"x": fold.bounds.x,
			"y": fold.bounds.y,
			"width": fold.bounds.width,
			"height": fold.bounds.height,
			"posture": if fold.half_opened { "half-opened" } else { "flat" },
			"separating": fold.separating,
		})),
		"colorScheme": if viewport.color_scheme == ruvo_platform::ColorScheme::Dark { "dark" } else { "light" },
	})
}

/// consoleの種類を記録の重要度にする。
fn log_level(name: &str) -> LogLevel {
	match name {
		"debug" => LogLevel::Debug,
		"warn" => LogLevel::Warn,
		"error" => LogLevel::Error,
		_ => LogLevel::Info,
	}
}
