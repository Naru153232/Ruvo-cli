//! 共通Engineの入口。ホストから更新とイベントを受け取り、画面を返す。

use std::collections::HashMap;
use std::rc::Rc;

use base64::{Engine as _, prelude::BASE64_STANDARD};
use ruvo_platform::{
	Event, JsEngine, Lifecycle, LogLevel, NodeId, Platform, Scene, ScriptError, TextSystem, Time,
	Viewport,
};
use ruvo_protocol::{EngineError, EngineMessage, Update};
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
use crate::restyle::{Restyler, mark_matching, mark_resized_containers};
use crate::script::{self, Response, Scripts};
use crate::selection::selected_ranges;
use crate::sticky;
use crate::tree::{Reach, Tree};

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
	styles: StyleSet,
	scripts: Scripts,
	scene: Scene,
	/// ホストに渡してある、描画面の上に重ねる表示。
	pub(crate) overlays: Vec<ruvo_platform::Overlay>,
	/// ほかのものに隠れているので、Ruvo が描いている操作部品。
	covered: std::collections::BTreeSet<NodeId>,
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
		let resources = ruvo_protocol::Resources::unpack(data).map_err(|error| ScriptError {
			message: format!("Cannot open resources.json. {error}"),
			..Default::default()
		})?;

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
		// 配布版に再送はない。比較専用のバイト列とパスは残さず、書体だけをホストに委ねる。
		engine.font_assets = Default::default();
		engine.apply_styles(resources.styles, &[]);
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
			scripts: Scripts::default(),
			scene: Scene::default(),
			overlays: Vec::new(),
			covered: Default::default(),
			controls_moved: false,
			top: Scene::default(),
			front: None,
			input: Input::default(),
			measures: Default::default(),
			image_results: Default::default(),
			dirty: true,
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

	/// 開発サーバーから届いた変更を反映し、結果をサーバーに返す。失敗しても前の画面を保つ。
	pub fn apply_update(&mut self, update: Update) {
		let start = self.platform.now();

		self.set_allow_http(update.allow_http);
		self.apply_assets(update.assets, &update.removed, update.full_assets);
		self.apply_styles(update.styles, &update.removed);
		let entry = &update.entry;
		let result = self.scripts.apply(
			&mut self.js,
			entry,
			update.modules,
			&update.removed,
			update.reset_state,
		);
		let errors = self.collect(false);
		let failure = match result {
			Ok(true) => None,
			Ok(false) => Some(errors.first().cloned().unwrap_or_default()),
			Err(error) => Some(error),
		};
		// 評価中の例外は `failure` と同じなので、2回送らない。
		let rest = if failure.is_some() {
			&errors[errors.len().min(1)..]
		} else {
			&errors[..]
		};

		match failure {
			None => {
				let ms = self.platform.now() - start;

				self.platform.send(EngineMessage::Applied {
					rev: update.rev,
					ms,
				});
			}
			Some(error) => self.report(&error, Some(update.rev)),
		}

		for error in rest {
			self.report(error, None);
		}

		self.settle();
	}

	/// 設定の `allowHttp` を、宛先を調べる各機能に伝える。
	fn set_allow_http(&mut self, allowed: bool) {
		self.services.allow_http = allowed;
		self.media.allow_http = allowed;
	}

	/// 暗号化しない通信を許しているか。
	pub(crate) fn allows_http(&self) -> bool {
		self.services.allow_http
	}

	/// スタイルを入れ替える。JSは動かさない。
	fn apply_styles(&mut self, styles: Vec<ruvo_protocol::Style>, removed: &[String]) {
		let before = self.styles.snapshot();
		let mut changed = self.styles.remove(removed);

		if !styles.is_empty() {
			changed = true;

			// `ruvo dev` は同じ検査をして自分で表示するので、開発サーバーには送らない。
			for warning in self.styles.replace(styles) {
				self.platform.log(LogLevel::Warn, &warning);
			}
		}

		if changed {
			self.tree.depends_on_siblings = self.styles.depends_on_siblings;
			self.tree.has_containers = self.styles.has_containers;
			self.tree.outer = Some(self.styles.outer_names());

			match self.styles.changed_since(&before) {
				Some(rules) => mark_matching(&mut self.tree, &rules),
				None => self.restyle_all(),
			}
		}
	}

	/// すべての要素のスタイルを計算し直す印を付ける。
	fn restyle_all(&mut self) {
		let root = self.tree.root.map(|root| (root, Reach::Subtree));

		self.tree.restyle.extend(root);
		self.dirty = true;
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
		self.scene.commands.shrink_to_fit();
		self.tree.restyle.shrink_to_fit();
		self.tree.image_owners.shrink_to_fit();
		self.image_results.shrink_to_fit();
		self.commands.shrink_to_fit();
	}

	/// OSがアプリに渡したリンクを伝え、対応する画面を開いたかを返す。
	///
	/// 送り手はほかのアプリやWebページでもあり得る。形だけをここで確かめ、開いてよい
	/// 接頭辞と画面はアプリのRouterが調べる。内容は記録に出さない。
	pub fn open_link(&mut self, url: &str) -> bool {
		if url.is_empty() || url.len() > LINK_BYTES || url.chars().any(char::is_control) {
			return false;
		}

		let opened = self.emit(0, "link", json!({ "url": url }));

		self.settle();
		opened
	}

	/// 利用者が押した通知を伝える。リンクが付いていれば、リンク起動と同じく画面を開く。
	///
	/// このアプリが出した通知かはホストが確かめる。ここでは識別子とリンクの形を確かめ、
	/// 開いてよい画面はアプリの Router が調べる。
	pub fn open_notification(&mut self, id: Option<&str>, link: Option<&str>) {
		let id = id.filter(|id| crate::notifications::valid_id(id));
		let link = link.filter(|url| {
			!url.is_empty() && url.len() <= LINK_BYTES && !url.chars().any(char::is_control)
		});

		self.emit(0, "notification", json!({ "id": id, "link": link }));

		if let Some(url) = link {
			self.emit(0, "link", json!({ "url": url }));
		}

		self.settle();
	}

	/// OS 固有の機能が続けて届ける値を、アプリの `onNativeEvent` に渡す。
	///
	/// センサーの値、通信状態の変化、購入の更新などに使う。名前と大きさを確かめ、
	/// JSON として読めない値は捨てる。中身は記録に出さない。
	pub fn native_event(&mut self, module: &str, name: &str, data: &str) {
		let named = |text: &str| {
			!text.is_empty()
				&& text.len() <= ruvo_platform::NATIVE_NAME_BYTES
				&& text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
		};

		if !named(module) || !named(name) || data.len() > ruvo_platform::NATIVE_ARGS_BYTES {
			return;
		}

		let Ok(data) = serde_json::from_str::<serde_json::Value>(data) else {
			return;
		};

		self.emit(
			0,
			"native",
			json!({ "module": module, "name": name, "data": data }),
		);
		self.settle();
	}

	/// 同じ画面から要求された一件分の概算位置だけを引き渡す。
	pub fn complete_location(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::LocationFix, ruvo_platform::DeviceError>,
	) {
		match self
			.location
			.complete(&mut self.js, self.platform.now(), token, result)
		{
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.collect_and_report(false);
		self.settle();
	}

	/// ホストが UI スレッドで通信や保存などの結果を返す。中止した依頼の結果は捨てる。
	pub fn complete_service(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::ServiceReply, ruvo_platform::DeviceError>,
	) {
		if self.remote_images.owns(token) {
			self.finish_remote_image(token, result);
			return self.settle();
		}

		match self
			.services
			.complete(&mut self.js, self.platform.now(), token, result)
		{
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.collect_and_report(false);
		self.settle();
	}

	/// ホストが UI スレッドで再生の変化を伝える。閉じた後に届いたものは捨てる。
	pub fn media_event(&mut self, id: u64, event: ruvo_platform::MediaEvent) {
		match self
			.media
			.event(&mut self.platform, &mut self.js, id, event)
		{
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.drop_closed_overlays();
		self.collect_and_report(false);
		self.settle();
	}

	/// 閉じた動画の表示が残っていれば、次の画面で外す。
	fn drop_closed_overlays(&mut self) {
		let is_stale = self.overlays.iter().any(|overlay| match &overlay.content {
			ruvo_platform::OverlayContent::Video { media, .. } => !self.media.is_video(*media),
			ruvo_platform::OverlayContent::Native { .. }
			| ruvo_platform::OverlayContent::Control(_)
			| ruvo_platform::OverlayContent::Glass { .. } => false,
		});

		if is_stale {
			self.dirty = true;
		}
	}

	/// 照合に成功した撮影結果だけを一度 JS に伝え、応答後の描画を予約する。
	pub fn complete_capture(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::CameraFrame, ruvo_platform::DeviceError>,
	) {
		match self
			.camera
			.complete(&mut self.js, self.platform.now(), token, result)
		{
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.collect_and_report(false);
		self.settle();
	}

	/// ホストが UI スレッドで通知結果を返す。中止後の古い応答では JS を起こさない。
	pub fn complete_notification(
		&mut self,
		token: u64,
		result: Result<ruvo_platform::NotificationOutcome, ruvo_platform::DeviceError>,
	) {
		match self
			.notifications
			.complete(&mut self.js, self.platform.now(), token, result)
		{
			Ok(false) => return,
			Ok(true) => (),
			Err(error) => self.report(&error, None),
		}

		self.collect_and_report(false);
		self.settle();
	}

	/// 画面の大きさなどを変える。
	fn set_viewport(&mut self, viewport: Viewport) -> bool {
		if self.viewport == viewport {
			return true;
		}

		self.viewport = viewport;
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
		let is_press = id != 0 && matches!(kind, "click" | "longpress" | "contextmenu" | "control")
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

		if kind == "device" {
			if let Err(error) = gesture.request(&mut self.platform, &mut self.js, target, &op[2..])
			{
				self.report(&error, None);
			}

			return;
		}

		if kind == "screen" {
			if let Some(options) = op.get(2).and_then(crate::screen::parse) {
				self.platform.set_screen(options);
			}

			return;
		}

		if kind == "window" {
			if let Some(options) = op.get(2).and_then(crate::window::parse) {
				self.platform.set_window(options);
			}

			return;
		}

		if kind == "menu" {
			if let Some(menus) = op.get(2).and_then(crate::menu::parse) {
				self.platform.set_menu(menus);
			}

			return;
		}

		if kind == "dialog" {
			let id = target as u32;

			match op.get(2) {
				None | Some(Value::Null) => self.platform.close_dialog(id),
				Some(value) => {
					if let Some(request) = crate::dialog::parse(id, value) {
						self.platform.open_dialog(request);
					}
				}
			}

			return;
		}

		if kind == "location" {
			if let Err(error) =
				self.location
					.request(&mut self.platform, &mut self.js, gesture, target, &op[2..])
			{
				self.report(&error, None);
			}

			return;
		}

		// 素材は Engine が持っているので、OS に頼まずにその場で返す。
		if kind == "service"
			&& let [Value::String(method), Value::String(source)] = &op[2..]
			&& method == "readAsset"
		{
			let data = source
				.strip_prefix(ruvo_protocol::ASSET_PREFIX)
				.and_then(|id| self.assets.get(id))
				.map(|bytes| Some(BASE64_STANDARD.encode(&**bytes)))
				.ok_or(ruvo_platform::DeviceError::Io);
			let now = self.platform.now();

			if let Err(error) = crate::device::reply(&mut self.js, now, target, data) {
				self.report(&error, None);
			}

			return;
		}

		if kind == "service" {
			if let Err(error) =
				self.services
					.request(&mut self.platform, &mut self.js, gesture, target, &op[2..])
			{
				self.report(&error, None);
			}

			if std::mem::take(&mut self.services.refused_http) {
				self.log(LogLevel::Error, HTTP_REFUSED);
			}

			return;
		}

		if kind == "media" {
			if let Err(error) = self.media.request(
				&mut self.platform,
				&mut self.js,
				&self.assets,
				target,
				&op[2..],
			) {
				self.report(&error, None);
			}

			if std::mem::take(&mut self.media.refused_http) {
				self.log(LogLevel::Error, HTTP_REFUSED);
			}

			self.drop_closed_overlays();
			return;
		}

		if kind == "camera" {
			if let Err(error) =
				self.camera
					.request(&mut self.platform, &mut self.js, gesture, target, &op[2..])
			{
				self.report(&error, None);
			}

			return;
		}

		if kind == "notification" {
			if let Err(error) = self.notifications.request(
				&mut self.platform,
				&mut self.js,
				gesture,
				target,
				&op[2..],
			) {
				self.report(&error, None);
			}

			return;
		}

		if kind == "widget" {
			if let Err(error) = crate::widgets::request(
				&mut self.platform,
				&mut self.js,
				&self.styles,
				target,
				&op[2..],
			) {
				self.report(&error, None);
			}

			return;
		}

		if kind == "storage" {
			if let Err(error) =
				crate::storage::request(&mut self.platform, &mut self.js, target, &op[2..])
			{
				self.report(&error, None);
			}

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
		paint(Painter {
			stacking: Stacking::new(&self.tree),
			tree: &self.tree,
			text: &mut self.text,
			viewport: &self.viewport,
			caret_visible: self.input.caret_visible(now),
			bars: &self.input.scrolling.bars,
			selected: selected_ranges(&self.tree),
			commands,
			outlines: Vec::new(),
			overlays: Default::default(),
			native_glass: self.platform.supports_glass(),
			glass: None,
			glass_container: None,
			layers: Default::default(),
			displaced: 0,
			controls: crate::paint::Controls::new(self.covered.clone()),
			separates: self.platform.separates_moving(),
			moving: None,
		})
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
