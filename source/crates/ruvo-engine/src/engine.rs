//! 共通Engineの入口。ホストから更新とイベントを受け取り、画面を返す。

mod host_events;
mod layer;
mod recovery;
mod reorder;
mod requests;
mod updates;

use std::collections::HashMap;
use std::rc::Rc;

use ruvo_platform::{
	Event, JsEngine, Lifecycle, LogLevel, NodeId, Platform, Rect, Scene, ScriptError, TextSystem,
	Time, Viewport,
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

/// スクロールがこのミリ秒だけ止まったら、読み上げ情報を作り直す。
const SEMANTICS_QUIET: Time = 150.0;
/// 連続した移動中でも、Web と同じく最初の延期から 1 秒以内に更新する。
const SEMANTICS_LIMIT: Time = 1000.0;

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
	/// CSS と一緒に反映する素材の差分。失敗した更新では表示中のものを解放しない。
	pending_assets: updates::PendingAssets,
	scripts: Scripts,
	recovery: recovery::Recovery,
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
	/// ホストがガラスごとに中身を表示できるときだけ、要素番号と描画命令を持つ。
	glass_children: Option<Vec<(NodeId, Scene)>>,
	/// 手前の面に分けた動いている画面。
	front: Option<ruvo_platform::Front>,
	/// 直前の描画での、手前の面の採否の理由。
	front_note: Option<crate::paint::FrontNote>,
	pub(crate) input: Input,
	/// 行の大きさの通知。
	pub(crate) measures: Measures,
	/// アプリに知らせる画像の読み込みの結果。番号と、成功なら大きさ。
	pub(crate) image_results: Vec<(u64, Option<ruvo_platform::Size>)>,
	/// 描き直しが必要か。
	pub(crate) dirty: bool,
	/// 前に [`Self::take_repaint`] を呼んでから、画素の変わりうる更新があったか。
	pub(crate) repaint: bool,
	/// 前の画面の命令に使った領域。次の画面を作ってから見比べるため、2 つを入れ替えて使う。
	spare_commands: Vec<ruvo_platform::Command>,
	/// 前に [`Self::take_scrolled`] を呼んでから、要素をスクロールしたか。
	pub(crate) scrolled: bool,
	/// スクロール中で後回しにした読み上げ情報を、作り直す時刻。
	semantics_at: Option<Time>,
	/// 次のスクロールで延ばさない、読み上げ情報の更新期限。
	semantics_limit: Option<Time>,
	/// 前の描画で読み上げ情報を判断したときのフォーカス。
	semantics_focus: Option<NodeId>,
	/// スクロール中に描いた画素を使い回す状態。
	layers: layer::Layers,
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

		js.eval(recovery::PACKAGED_SCRIPT, script)?;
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
			pending_assets: updates::PendingAssets::default(),
			scripts: Scripts::default(),
			recovery: recovery::Recovery::default(),
			scene: Scene::default(),
			overlays: Vec::new(),
			covered: Default::default(),
			tintable: Vec::new().into(),
			diagnostic: None,
			controls_moved: false,
			top: Scene::default(),
			glass_children: None,
			front: None,
			front_note: None,
			input: Input::default(),
			measures: Default::default(),
			image_results: Default::default(),
			dirty: true,
			repaint: true,
			spare_commands: Vec::new(),
			scrolled: false,
			semantics_at: None,
			semantics_limit: None,
			semantics_focus: None,
			layers: Default::default(),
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

		Self::configure_script(&mut engine);
		engine.settle();
		engine
	}

	/// 初回も強制終了からの復旧時も、モジュールの評価前にホストと表示環境を伝える。
	fn configure_script(engine: &mut Self) {
		let (storage, files) = engine.platform.storage().map_or((false, false), |s| {
			(s.supports_settings(), s.supports_files())
		});
		let support = engine.platform.device_support();
		let screen = engine.platform.screen_support();
		let services = engine.platform.service_support();
		let media = engine.platform.media_support();
		let dialogs = engine.platform.dialog_support();
		// Windows の暦など、標準寸法を調べるために実物を作る部品もある。
		// SDK への通知と色の判定には同じ一度の問い合わせ結果を使う。
		let controls = engine.platform.controls();
		let host = json!({
			"name": engine.platform.name(), "locale": engine.platform.locale(), "storage": storage, "files": files,
			"motionEnd": true,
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
				"popover": dialogs.popover,
				"month": dialogs.month,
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
			"controls": controls.iter().map(|control| (control_key(control), json!({
				"width": control.width, "height": control.height, "options": control.options,
			}))).collect::<serde_json::Map<_, _>>(),
		});

		engine.tintable = controls
			.into_iter()
			.filter(|control| control.options.contains(&"tint"))
			.map(|control| (control.kind, control.variant))
			.collect();
		engine.styles.set_platform(engine.platform.name());
		engine.emit(0, "hostInfo", host);
		engine.emit(0, "viewport", viewport_payload(&engine.viewport));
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
		self.release_layer();
		self.remote_images.forget();
		// 表示中の `svg` 要素が使っている結果だけを残す。
		self.svg_cache
			.retain(|_, image| Rc::strong_count(image) > 1);
		self.svg_cache.shrink_to_fit();
		self.file_vectors
			.retain(|_, (_, image)| image.strong_count() != 0);
		self.file_vectors.shrink_to_fit();
		self.scene.commands.shrink_to_fit();
		self.spare_commands = Vec::new();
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
		// 描画面の大きさや向きが変わると、ホストの持つ画素は使えない。
		self.repaint = true;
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

			if background {
				self.release_layer();
			}

			if background && let Err(error) = self.location.pause(&mut self.platform, &mut self.js)
			{
				self.report(&error, None);
			}

			self.media.set_background(&mut self.platform, background);

			if !background {
				self.retry_restart();
			}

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

		if !self.background {
			self.restart_if_due(now);
			self.tree.start_delayed_motion(now);
		}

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

		// 移動が止まるか更新期限が来たら、もう1回描いてホストに読み上げ情報を作り直させる。
		if !self.background && self.semantics_at.is_some_and(|at| at <= now) {
			self.semantics_at = None;
			self.dirty = true;
		}

		self.collect_and_report(false);
	}

	/// JSの処理を動かす。
	fn run_script(&mut self, function: &str, now: Time) {
		if self.js.needs_restart() {
			return;
		}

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
			if self.js.needs_restart() {
				break;
			}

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

			self.prepare_tree(&output.ops);

			if self.tree.nodes.is_empty() {
				self.tree.nodes.reserve(script::initial_nodes(&output.ops));
			}

			for op in output.ops {
				self.apply_op(&op, &mut gesture);

				if self.js.needs_restart() {
					break;
				}
			}

			if idle {
				break;
			}
		}

		if self.js.needs_restart() {
			self.stop_script();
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

		self.tree.visual_only = false;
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

	/// 次の描画か JS の呼び出しが要るかを返す。背面にいる間はどちらも休む。
	pub fn needs_frame(&self) -> bool {
		!self.background && (self.js_frame || self.needs_paint())
	}

	/// JS の呼び出しとは別に、配置や描画の更新が残っているかを返す。
	fn needs_paint(&self) -> bool {
		self.dirty
			|| self.has_layer_move()
			|| self.tree.needs_layout
			|| !self.tree.restyle.is_empty()
			|| !self.tree.moving.is_empty()
			|| self.input.scrolling.is_moving()
			|| self.input.auto_scroll.is_some()
			|| self.measures.is_pending()
			|| self.tree.motion_events.is_pending()
			|| !self.commands.is_empty()
	}

	/// 始まるのを待っている CSS の動きがあるかを返す。待つ間は描画を頼まないので、
	/// 動きの終わりまで進めたいホストが使う。
	pub fn has_delayed_motion(&self) -> bool {
		self.tree.next_motion().is_some()
	}

	/// 文字入力やスクロールの後処理、画面切り替えがあるときは表示を省かない。
	fn can_reuse_frame(&self) -> bool {
		!self.needs_paint()
			&& !self.scrolled
			&& self.image_results.is_empty()
			&& self.focused_input().is_none()
			&& self.tree.transition.is_none()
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
		let semantics_wake = self.semantics_at.filter(|_| !self.background);
		let motion_wake = self.tree.next_motion().filter(|_| !self.background);
		let restart_wake = self.recovery.next_wake().filter(|_| !self.background);
		let wakes = [
			js_wake,
			self.input.next_wake(),
			storage_wake,
			semantics_wake,
			motion_wake,
			restart_wake,
		];
		let wake = wakes.into_iter().flatten().reduce(f64::min);

		if wake != self.requested_wake {
			self.requested_wake = wake;
			self.platform.wake_at(wake);
		}
	}

	/// 最新の画面を返す。変わったものがなければ前と同じ結果を返す。
	pub fn frame(&mut self) -> &Scene {
		self.frame_for_display();
		&self.scene
	}

	/// ホストに渡す画面を更新する。JS の時計だけを進め、見た目に変更がなければ
	/// `None` を返す。ホストは直前の画素を保ち、次の描画依頼や通信の処理は続ける。
	pub fn frame_for_display(&mut self) -> Option<&Scene> {
		if !self.needs_frame() {
			// ウィンドウが再び現れたときなど、ホストからの描き直しには応じる。
			self.tree.visual_only = false;
			self.repaint = true;
			return Some(&self.scene);
		}

		self.advance_frame(true).then_some(&self.scene)
	}

	/// 前に呼んでから画素の変わりうる更新があったかを返し、記録を消す。
	///
	/// 偽なら、画面の命令も使う画像も前と同じなので、描画と表示を省いてよい。描き損ねたら
	/// [`Self::invalidate`] で戻す。ホストが画素を失ったか、OS が描き直しを求めたときは、
	/// この結果によらず描く。読み上げ情報と重ねる部品は、画素が同じでも変わることがある。
	pub fn take_repaint(&mut self) -> bool {
		std::mem::take(&mut self.repaint)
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

	/// 各描画の直後に、直前の読み上げ情報を維持できるかを返す。
	/// スクロールとフォーカスの変化を取り出す前に調べる。
	pub fn keeps_semantics(&self) -> bool {
		self.tree.visual_only
			&& !self.scrolled
			&& self.semantics_focus == self.tree.interaction.focus
	}

	/// 通常のスクロールだけなら、読み上げ位置の更新を待てる。
	/// 部品が操作を引き受けた間は、指に追従する行と周りの行が別々に動くので待たない。
	/// 独自のタイマーを使う Web と、それ以外のホストで同じ判断をする。
	pub fn scrolled_without_focus_change(&mut self) -> bool {
		let focus = self.tree.interaction.focus;
		let previous = std::mem::replace(&mut self.semantics_focus, focus);

		self.take_scrolled() && focus == previous && !self.input.holds_pointer()
	}

	/// 描画直後の読み上げ情報の作り直しを、移動が止まるか期限が来るまで後回しにする。
	pub fn defer_semantics(&mut self) -> bool {
		let now = self.platform.now();

		if !self.scrolled_without_focus_change()
			|| self.semantics_limit.is_some_and(|limit| now >= limit)
		{
			self.semantics_limit = None;

			if self.semantics_at.take().is_some() {
				self.settle();
			}

			return false;
		}

		let limit = *self.semantics_limit.get_or_insert(now + SEMANTICS_LIMIT);

		self.semantics_at = Some((now + SEMANTICS_QUIET).min(limit));
		self.settle();
		true
	}

	/// 見た目に変化がなくても、次の画面を描き直す。
	/// 同じ番号の画像の中身だけを差し替えたホストも、これを呼ぶ。
	pub fn invalidate(&mut self) {
		self.repaint = true;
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

	/// 直前の描画で、動いている画面を手前の面に分けたかどうかの理由。対象がなければ `None`。
	pub fn front_note(&self) -> Option<(&'static str, f32, f32)> {
		self.front_note
	}

	/// 直前の画面で、OS のガラスより手前の面に描くもの。ガラスがなければ None。
	pub fn glass_layer(&self) -> Option<&Scene> {
		(!self.top.commands.is_empty()).then_some(&self.top)
	}

	/// ガラスの変形に中身を追従させるホストが、初回の描画前に呼ぶ。
	pub fn enable_glass_children(&mut self) {
		self.glass_children.get_or_insert_default();
	}

	/// 個々のガラスの左上を原点として描く中身。前回から消えたものはホストが外す。
	pub fn glass_children(&self) -> &[(NodeId, Scene)] {
		self.glass_children.as_deref().unwrap_or_default()
	}

	/// 支援技術や開発時の明示的な変更を1枚に反映する。
	/// 背面では JS のフレーム処理や慣性スクロールを進めず、次の描画も予約しない。
	pub fn snapshot_frame(&mut self) -> &Scene {
		self.advance_frame(false);
		&self.scene
	}

	/// 時刻を進め、表示を更新する。明示的な撮影では必ず命令を作り直す。
	fn advance_frame(&mut self, reuse: bool) -> bool {
		let now = self.platform.now();

		self.tree.start_delayed_motion(now);

		// アニメーションだけで始まった描画でも、途中でアプリの更新や配置があれば取り消す。
		self.tree.visual_only = !self.tree.moving.is_empty()
			&& self.no_other_updates()
			&& !self.input.scrolling.is_moving()
			&& self.input.auto_scroll.is_none()
			&& !self.has_layer_move()
			&& !self.scrolled;

		if !self.background {
			if self.js_frame {
				let idle = reuse && self.can_reuse_frame();

				self.run_script("frame", now);
				self.collect_and_report(false);

				// 状態を変更しなかった requestAnimationFrame のたびに、画面全体を
				// 描き直さない。次のコールバックとタイマーは通常どおり予約する。
				if idle && self.can_reuse_frame() {
					self.settle();
					return false;
				}
			}

			self.advance_scroll(now);
			self.auto_scroll(now);
		}

		// スクロール位置だけが変わったなら、命令は前のままにして、描いた中身をずらす。
		if self.move_layer() {
			self.repaint = true;
			self.settle();
			return true;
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

		self.sync_blink(now);

		// 2 つ前の画面の領域を使い回し、描くたびに確保し直さない。
		let commands = std::mem::take(&mut self.spare_commands);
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
			glass_children,
			front,
			front_note,
			..
		} = painted;

		let top = Scene {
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

		self.glass_children = glass_children;
		self.front_note = front_note;
		self.replace_scene(scene, top, front);
		self.update_overlays(overlays);
		self.dirty = false;

		// 背面での明示的な撮影中に終わった動きも、復帰時の最初の描画で伝える。
		if !self.background {
			self.emit_motion_events();
		}

		self.settle();
		true
	}

	/// 作った命令を前の画面と入れ替え、画素が変わりうるかを記録する。
	fn replace_scene(&mut self, scene: Scene, top: Scene, front: Option<ruvo_platform::Front>) {
		// 画面の移り変わりでは、命令が同じでもホストが移る前後の画像を用意する。
		self.repaint |= self.tree.transition.is_some()
			|| self.scene != scene
			|| self.top != top
			|| self.front != front;
		self.front = front;
		self.top = top;
		self.spare_commands = std::mem::replace(&mut self.scene, scene).commands;
		// 古い命令が使う文字や画像は、次の描画を待たずに手放す。
		self.spare_commands.clear();
	}

	/// 今の要素から描画命令を作る。`commands` は使い回す領域。
	fn paint(&mut self, now: Time, commands: Vec<ruvo_platform::Command>) -> crate::paint::Painted {
		let embed = self.glass_children.is_some();
		let mut painter = self.painter(now, commands);

		// メニューのプレビューなど、1 枚にまとめる描画では中身を分けない。
		painter.glass_children = embed.then(Vec::new);
		paint(painter)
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
			bounds: Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height),
			caret_visible: self.input.caret_visible(now),
			bars: &self.input.scrolling.bars,
			selected: selected_ranges(&self.tree),
			commands,
			inline_text: None,
			outlines: Vec::new(),
			overlays: Default::default(),
			native_glass: self.platform.supports_glass(),
			glass: None,
			glass_children: None,
			glass_container: None,
			blend: None,
			layers: Default::default(),
			displaced: 0,
			controls: crate::paint::Controls::new(self.covered.clone(), self.tintable.clone()),
			separates: self.platform.separates_moving(),
			moving: None,
			front_note: None,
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
		self.tree.start_delayed_motion(now);
		let changed =
			self.tree.needs_layout || !self.tree.restyle.is_empty() || !self.tree.moving.is_empty();

		self.dirty |= changed;
		self.tree.revealed.clear();
		let reordered = std::mem::take(&mut self.tree.reordering);
		let (positions, list_rows) = self.reorder_positions(&reordered);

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
			self.tree.visual_only = false;
			let anchors = measure::anchors(&self.tree, &reordered);
			let pages = crate::scroll::paged(&self.tree);

			layout(&mut self.tree, &mut self.text, &self.viewport);
			self.apply_containers(now);
			self.settle_rows(positions, now);
			overflow::update(&mut self.tree);
			self.restore_anchors(anchors);
			let moved = self.keep_pages(pages);

			self.measures.note_scrolls(moved);
			self.clamp_scroll();
			// 仮想一覧は先頭行の補正や末尾の制限を済ませ、画面上で動く距離だけを使う。
			self.settle_rows(list_rows, now);
			self.measure_rows();
		} else if self.tree.needs_overflow && overflow::update(&mut self.tree) {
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
