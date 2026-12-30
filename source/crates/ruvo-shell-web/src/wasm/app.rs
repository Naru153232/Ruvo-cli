//! Engine と描画、ブラウザの入力欄をまとめて持つ。

use ruvo_engine::{EditCommand, Engine, Motion, NativePage, SelectionEnd};
use ruvo_platform::msg;
use ruvo_platform::{
	AutoFill, Capitalize, EnterKey, Event, InputHints, Point, Renderer, ScriptError, TextInput,
	TextInputKind, TextSelection, Viewport,
};
#[cfg(not(feature = "packaged"))]
use ruvo_protocol::{EngineMessage, ServerMessage};

use super::ffi;
use super::fonts::FontTable;
use super::js::BrowserJs;
use super::platform::BrowserPlatform;
use super::renderer::CanvasRenderer;
use crate::edit::{EditState, EditStep, plan_edit};
use crate::text::BrowserText;

/// ページごとに1つだけ動くアプリ。
pub struct App {
	engine: Engine<BrowserPlatform, BrowserJs, BrowserText<FontTable>>,
	renderer: CanvasRenderer,
	last_semantics: Vec<ruvo_platform::SemanticsNode>,
	/// ブラウザのスクロールに任せた中身を、最後に描いた位置と余分。任せていなければ None。
	native: Option<(f32, f32)>,
}

/// Engine の処理が終わった後に、ブラウザの入力欄へ反映する内容。
///
/// 要素のフォーカスを変えると、ブラウザのイベントが同期で届いて [`App`] を使う。
/// そのため [`App`] の借用を終えてから [`apply`](Self::apply) を呼ぶ。
pub enum TextInputUpdate {
	Start {
		id: u64,
		text: String,
		numbers: [f32; 13],
	},
	Stop,
}

impl App {
	/// 配布時は、同梱のスタイルと素材を初期データとして受け取る。
	#[cfg_attr(
		not(feature = "packaged"),
		allow(unused_variables, reason = "開発時は接続後に届く")
	)]
	pub fn new(initial: String, viewport: Viewport) -> Result<Self, ScriptError> {
		let fonts = FontTable::default();
		let text = BrowserText::new(fonts.clone());
		#[cfg(not(feature = "packaged"))]
		let engine = Engine::new(BrowserPlatform::default(), BrowserJs, text, viewport)?;
		#[cfg(feature = "packaged")]
		let engine = {
			let resources = serde_json::from_str(&initial).map_err(|error| ScriptError {
				message: msg!("app.assets_read", error),
				..Default::default()
			})?;

			Engine::from_package(
				BrowserPlatform::default(),
				BrowserJs,
				text,
				viewport,
				resources,
			)?
		};
		let mut app = Self {
			engine,
			renderer: CanvasRenderer::new(fonts),
			last_semantics: Vec::new(),
			native: None,
		};

		app.resize(viewport);
		Ok(app)
	}

	/// 開発サーバーに接続したので、起動ごとに変わるトークンを添えて名乗る。応答として全件が届く。
	#[cfg(not(feature = "packaged"))]
	pub fn connected(&mut self, token: String) {
		ffi::send(&EngineMessage::hello(token, "web").to_json());
	}

	/// 開発サーバーからのメッセージを処理する。
	#[cfg(not(feature = "packaged"))]
	pub fn receive(&mut self, text: &str) {
		match ServerMessage::from_json(text) {
			Ok(ServerMessage::Update(update)) => self.engine.apply_update(update),
			Ok(ServerMessage::Diagnostic { message }) => {
				ffi::diagnostic(message.as_deref().unwrap_or(""))
			}
			Err(error) => ffi::log(3, &msg!("dev.bad_response_web", error)),
		}
	}

	/// 入力や状態の変化を渡す。Engine かアプリが処理したら true を返す。
	pub fn handle(&mut self, event: Event) -> bool {
		self.engine.handle(event)
	}

	/// 最後の右クリックで、アプリがメニューを開いたかを返す。
	pub fn context_menu_used(&self) -> bool {
		self.engine.context_menu_used()
	}

	/// 再生の変化を渡す。
	#[cfg(any(feature = "media", not(feature = "packaged")))]
	pub fn media_event(&mut self, id: u64, event: ruvo_platform::MediaEvent) {
		self.engine.media_event(id, event);
	}

	/// ブラウザがフォントの準備を終えたので、文字を測り直して配置し直す。
	pub fn fonts_loaded(&mut self) {
		if let Err(error) = self.engine.register_font(Vec::new()) {
			ffi::log(3, &error);
		}
	}

	/// 描画面の大きさなどを変え、消えた中身をその場で描き直す。
	pub fn set_viewport(&mut self, viewport: Viewport) {
		self.resize(viewport);
		self.engine.handle(Event::Viewport(viewport));
		self.draw();
	}

	/// 描画面を物理ピクセルの大きさに合わせる。
	fn resize(&mut self, viewport: Viewport) {
		let pixels = |length: f32| (length * viewport.scale).round().max(1.0) as u32;

		self.renderer
			.resize(pixels(viewport.width), pixels(viewport.height));
	}

	/// 押した結果、入力欄が編集中になっていれば、その場で画面を進める。
	///
	/// Engine は入力欄の位置と種類を画面の更新のときに決める。iOS Safari は、利用者の操作の
	/// 処理中にフォーカスしないとキーボードを出さないので、次の画面更新まで待てない。
	pub fn prepare_text_input(&mut self) {
		if self.engine.text_input_state().is_some() {
			self.draw();
		}
	}

	/// 今の画面を描く。
	pub fn draw(&mut self) {
		let scene = self.engine.frame();

		if let Err(error) = self.renderer.render(scene) {
			ffi::log(3, &error.to_string());
		}

		self.sync_native();

		// スクロール中は位置が毎回変わる。全要素の読み上げ情報を毎フレーム作り直して
		// DOM に写すと重いので、止まってからまとめて渡す。
		if self.engine.take_scrolled() {
			ffi::semantics_later();
			return;
		}

		self.publish_semantics();
	}

	/// 画面の主なスクロールをブラウザに任せられるかを調べ、任せた中身を描く。
	fn sync_native(&mut self) {
		if let Some(page) = self.engine.native_page() {
			self.engine.set_native_scroll(Some(page.id));
			self.draw_native(page);
		} else if self.native.take().is_some() {
			self.engine.set_native_scroll(None);
			ffi::native_end();
			// 任せていた間のスクロールバーと指の操作を、Engine に戻して描き直す。
			self.engine.invalidate();
			ffi::request_frame();
		}
	}

	/// ブラウザのスクロールの中に置く面を描く。
	fn draw_native(&mut self, page: NativePage) {
		// 上下の余分。大きいほど描き直しは減り、1回の描画は重くなる。
		let margin = (page.rect.height * 0.5).ceil();
		let Some(scene) = self.engine.native_scene(page, margin) else {
			return;
		};
		let pixels = |length: f32| (length * scene.scale).round().max(1.0) as u32;
		let rect = page.rect;
		let place = [rect.x, rect.y, rect.width, rect.height];

		self.native = Some((page.top, margin));
		ffi::native_layout(place, page.height, page.top, margin);
		ffi::draw_target(1);
		self.renderer
			.resize(pixels(scene.size.width), pixels(scene.size.height));

		if let Err(error) = self.renderer.render(&scene) {
			ffi::log(3, &error.to_string());
		}

		ffi::draw_target(0);
	}

	/// ブラウザのスクロールが動いた。描いた範囲を出そうになったら描き足す。
	pub fn native_scroll(&mut self, top: f32) {
		let Some((painted, margin)) = self.native else {
			return;
		};

		self.engine.native_scroll_to(top);

		// 描き足すときは、通知を受けたアプリの変更を配置してから描くため、全体を描き直す。
		if (top - painted).abs() > margin * 0.6 || self.engine.native_surface_visible() {
			self.engine.invalidate();
			self.draw();
		}

		ffi::semantics_later();
	}

	/// ホイールを Engine が受けるかを返す。
	pub fn native_wheel(&self, point: Point, delta: Point) -> bool {
		self.engine.native_wheel(point, delta)
	}

	/// 読み上げ情報が変わっていれば、ブラウザに渡す。
	pub fn publish_semantics(&mut self) {
		let nodes = self.engine.semantics();

		if nodes != self.last_semantics {
			match ruvo_engine::encode_semantics(&nodes) {
				Ok(json) => {
					ffi::semantics(&json);
					self.last_semantics = nodes;
				}
				Err(error) => ffi::log(2, &error.to_string()),
			}
		}
	}

	/// 読み上げ要素の押下を共通の入力処理へ渡し、入力欄なら同じイベント内で準備する。
	pub fn activate(&mut self, id: u64) -> bool {
		let handled = self.engine.accessibility_activate(id);

		if handled {
			self.prepare_text_input();
		}

		handled
	}

	/// 支援技術からスライダーを1段階動かす。
	pub fn adjust(&mut self, id: u64, increase: bool) {
		self.engine.accessibility_adjust(id, increase);
	}

	/// ブラウザの入力欄で行われた編集を反映する。
	pub fn edit(&mut self, next: &EditState) {
		let Some(current) = self.edit_state() else {
			return;
		};

		for step in plan_edit(&current, next) {
			match step {
				EditStep::FinishComposing => self.engine.finish_composing(),
				EditStep::Replace(range, text) => self.engine.replace_text(Some(range), &text),
				EditStep::Select(range) => self.engine.set_selection(range),
				EditStep::Compose(text, selection) => self.engine.set_composing(&text, selection),
			}
		}

		// アプリが値を書き換えたときだけ、ブラウザ側を直す。
		// キャレットの移動に合わせて、変換候補の位置も動かす。
		self.engine.platform_mut().is_text_input_stale = true;
	}

	/// 入力欄の編集を元に戻すか、やり直す。
	pub fn restore_edit(&mut self, is_redo: bool) {
		let command = if is_redo {
			EditCommand::Redo
		} else {
			EditCommand::Undo
		};
		let has_changed = self.engine.edit(command);

		self.engine.platform_mut().is_text_input_stale |= has_changed;
	}

	/// ブラウザに伝えていない選択範囲があれば取り出す。
	pub fn take_text_selection(&mut self) -> Option<Option<TextSelection>> {
		self.engine.platform_mut().text_selection.take()
	}

	/// つまみで動かす、選択範囲の端を決める。
	pub fn hold_selection(&mut self, end: SelectionEnd) {
		self.engine.hold_selection(end);
	}

	/// 決めた端を、点に最も近い文字まで動かす。
	pub fn extend_selection(&mut self, point: Point) {
		self.engine.extend_selection(point);
	}

	/// 画面で選んだ文字があるかを返す。
	pub fn has_selected_text(&self) -> bool {
		self.engine.selected_text().is_some()
	}

	/// 画面で選んだ文字をコピーし、できたかを返す。
	pub fn copy_selected_text(&mut self) -> bool {
		self.engine.edit(EditCommand::Copy)
	}

	/// 画面の文字をすべて選び、選べたかを返す。
	pub fn select_all_text(&mut self) -> bool {
		self.engine.edit(EditCommand::SelectAll)
	}

	/// 複数行の入力欄のキャレットを動かす。
	pub fn move_caret(&mut self, to: Motion, extend: bool) {
		let has_moved = self.engine.edit(EditCommand::Move { to, extend });

		self.engine.platform_mut().is_text_input_stale |= has_moved;
	}

	/// 入力欄がフォーカスを失ったので、変換中の文字を確定する。
	pub fn finish_edit(&mut self) {
		self.engine.finish_composing();
	}

	/// 編集中の状態を読む。
	fn edit_state(&self) -> Option<EditState> {
		let state = self.engine.text_input_state()?;

		Some(EditState {
			text: state.text,
			selection: state.selection,
			is_backward: false,
			composing: state.composing,
		})
	}

	/// ブラウザの入力欄に反映する内容があれば取り出す。
	///
	/// `force` は、編集中なのにブラウザ側だけがフォーカスを失った場合に、もう一度始めさせる。
	pub fn take_text_input_update(&mut self, force: bool) -> Option<TextInputUpdate> {
		let id = self.engine.focused_input();
		let state = self.edit_state();
		let platform = self.engine.platform_mut();
		let is_stale = std::mem::take(&mut platform.is_text_input_stale);

		if !is_stale && !(force && platform.text_input.is_some()) {
			return None;
		}

		let Some(((input, state), id)) = platform.text_input.zip(state).zip(id) else {
			return Some(TextInputUpdate::Stop);
		};

		Some(TextInputUpdate::Start {
			id,
			numbers: describe_input(&input, &state),
			text: state.text,
		})
	}
}

impl TextInputUpdate {
	/// ブラウザの入力欄を変える。
	pub fn apply(self) {
		match self {
			Self::Start { id, text, numbers } => ffi::text_input_start(id, &text, &numbers),
			Self::Stop => ffi::text_input_stop(),
		}
	}
}

/// 入力欄の状態を数値の並びにする。
fn describe_input(input: &TextInput, state: &EditState) -> [f32; 13] {
	let kind = match input.kind {
		TextInputKind::Text => 0.0,
		TextInputKind::Number => 1.0,
		TextInputKind::Email => 2.0,
		TextInputKind::Url => 3.0,
		TextInputKind::Phone => 4.0,
		TextInputKind::Search => 5.0,
	};
	let caret = input.caret;
	let [enter_key, capitalize, autocorrect, fill] = describe_hints(&input.hints);

	[
		state.selection.start as f32,
		state.selection.end as f32,
		caret.x,
		caret.y,
		caret.width,
		caret.height,
		kind,
		f32::from(u8::from(input.secure)),
		f32::from(u8::from(input.multiline)),
		enter_key,
		capitalize,
		autocorrect,
		fill,
	]
}

/// 入力の補助への希望を数値にする。指定がなければ -1。番号は `web/text-input.js` の並びと
/// 一致させること。
fn describe_hints(hints: &InputHints) -> [f32; 4] {
	let enter_key = hints.enter_key.map(|key| match key {
		EnterKey::Enter => 0,
		EnterKey::Done => 1,
		EnterKey::Go => 2,
		EnterKey::Next => 3,
		EnterKey::Previous => 4,
		EnterKey::Search => 5,
		EnterKey::Send => 6,
	});
	let capitalize = hints.capitalize.map(|capitalize| match capitalize {
		Capitalize::None => 0,
		Capitalize::Sentences => 1,
		Capitalize::Words => 2,
		Capitalize::Characters => 3,
	});
	let fill = hints.fill.map(|fill| match fill {
		AutoFill::Off => 0,
		AutoFill::Username => 1,
		AutoFill::CurrentPassword => 2,
		AutoFill::NewPassword => 3,
		AutoFill::OneTimeCode => 4,
		AutoFill::Name => 5,
		AutoFill::GivenName => 6,
		AutoFill::FamilyName => 7,
		AutoFill::Email => 8,
		AutoFill::Phone => 9,
		AutoFill::Url => 10,
		AutoFill::Organization => 11,
		AutoFill::StreetAddress => 12,
		AutoFill::Region => 13,
		AutoFill::City => 14,
		AutoFill::PostalCode => 15,
		AutoFill::Country => 16,
		AutoFill::CardNumber => 17,
	});
	let number = |value: Option<u8>| value.map_or(-1.0, f32::from);

	[
		number(enter_key),
		number(capitalize),
		number(hints.autocorrect.map(u8::from)),
		number(fill),
	]
}
