//! ウィンドウの中身になるビュー。描画面、入力、IME を受け持つ。
//!
//! 主な機能
//! - マウス、ホイール、キーボードの受け取り
//! - NSTextInputClient による、日本語入力を含む文字入力
//! - 大きさ、倍率、配色の変化と、前面・背面の切り替えの通知
//!
//! ここは AppKit の呼び出しの受け口だけを持つ。イベントの作り方は event.rs、IME への答え方は
//! text_client.rs、Engine の依頼の反映は requests.rs に分けている。

use std::cell::{Cell, RefCell};
#[cfg(feature = "development")]
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
	NSEvent, NSMenuItem, NSMenuItemValidation, NSTextField, NSTextInputClient, NSTrackingArea,
	NSTrackingAreaOptions, NSView,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{
	NSArray, NSAttributedString, NSAttributedStringKey, NSNotification, NSPoint, NSRange,
	NSRangePointer, NSRect, NSTimer, NSUInteger,
};
use objc2_quartz_core::CADisplayLink;
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_engine::EditCommand;
use ruvo_platform::{Cursor, Event, Lifecycle, PointerPhase, TextInput, Viewport, WindowOptions};
use ruvo_shell_macos::keyboard::Keyboard;
use ruvo_shell_macos::mouse::Buttons;

use super::control::Cause;
use super::cursor;
use super::host::Host;
use super::surface;

/// [`HostView`] が持つ状態。
pub struct Ivars {
	pub events: ruvo_host_apple::Events<HostView, Host>,
	#[cfg(feature = "development")]
	pub link: RefCell<Option<Rc<DevLink>>>,
	/// macOS 14 より前では空。代わりに `frame_timer` を使う。
	pub display_link: RefCell<Option<Retained<CADisplayLink>>>,
	pub frame_timer: RefCell<Option<Retained<NSTimer>>>,
	pub wake: RefCell<Option<Retained<NSTimer>>>,
	/// 途中で失敗した処理があり、次の描画で描画領域から作り直す。
	pub redraw: Cell<bool>,
	pub lifecycle: Cell<Lifecycle>,
	/// 最後に Engine へ渡した画面の状態。
	pub viewport: Cell<Option<Viewport>>,
	/// メモリ不足の監視。
	pub(super) pressure: RefCell<Option<super::pressure::Monitor>>,
	/// 表示中の画面。
	pub image: RefCell<Option<CFRetained<CGImage>>>,
	pub cursor: Cell<Cursor>,
	pub buttons: RefCell<Buttons>,
	pub keyboard: RefCell<Keyboard>,
	/// キーの組み合わせとして、先に Engine へ渡したイベントの時刻。
	pub sent_key: Cell<f64>,
	/// 編集中の欄。
	pub input: Cell<Option<TextInput>>,
	/// IME が変換中だと考えているか。
	pub marked: Cell<bool>,
	pub accessibility: RefCell<super::accessibility::Accessibility>,
	pub status: RefCell<Option<Retained<NSTextField>>>,
	/// 最後に反映した、アプリが決めたウィンドウの設定。
	pub window: RefCell<WindowOptions>,
	/// まだ反映していない、アプリが決めたウィンドウの設定。
	pub next_window: RefCell<Option<WindowOptions>>,
	/// 受け付けた撮影。
	#[cfg(feature = "camera")]
	pub capture: RefCell<Option<super::camera::Capture>>,
	/// アプリがメニューバーに加えた項目。
	pub menus: RefCell<Vec<Retained<NSMenuItem>>>,
	/// Dock、メニューバーの項目、ツールバーなどの状態。
	#[cfg(feature = "mac")]
	pub features: RefCell<super::features::Features>,
	/// 描画面の上に重ねた動画と部品。
	pub overlays: RefCell<super::overlay::OverlayViews>,
	/// キーボードの入力を受けていると Engine に伝えた、OS の操作部品。
	pub typing_control: Cell<Option<ruvo_platform::NodeId>>,
	/// 開いている警告かメニュー。
	pub(super) dialog: RefCell<Option<super::dialog::Open>>,
	/// まだ開いていない依頼。
	pub waiting_dialogs: RefCell<Vec<ruvo_platform::DialogRequest>>,
	/// 開いているメニューで選ばれた項目。
	pub chosen: Cell<Option<usize>>,
	/// アプリの画面を一度でも表示したか。
	pub shown: Cell<bool>,
	/// 開いている共有の一覧。
	#[cfg(feature = "share")]
	pub share: RefCell<Option<super::share::Sharing>>,
	#[cfg(feature = "picker")]
	pub picker: RefCell<Option<super::picker::Picking>>,
}

ruvo_host_apple::guarded_class!(
	/// Engine の画面を表示し、入力を受け取る。
	// SAFETY: 上書きするメソッドは NSView の約束を守る。Drop はない。
	#[unsafe(super(NSView))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	pub struct HostView;

	/// 表示と状態の変化。
	impl HostView {
		/// Engine と同じく、左上を原点にする。
		#[unsafe(method(isFlipped))]
		fn is_flipped(&self) -> bool {
			true
		}

		/// キーボードの入力を受ける。
		#[unsafe(method(acceptsFirstResponder))]
		fn accepts_first_responder(&self) -> bool {
			true
		}

		/// `drawRect:` の代わりに `updateLayer` を使う。
		#[unsafe(method(wantsUpdateLayer))]
		fn wants_update_layer(&self) -> bool {
			true
		}

		/// AppKit がレイヤーを作り直したときなどに、同じ画面を表示し直す。
		#[unsafe(method(updateLayer))]
		fn update_layer(&self) {
			let image = self.ivars().image.borrow().clone();

			if let (Some(layer), Some(image)) = (self.layer(), image) {
				surface::present(&layer, &image);
			}
		}

		/// 預かった警告やメニューを開く番が来た。
		#[unsafe(method(ruvoOpenDialogs))]
		fn dialogs_due(&self) {
			self.open_dialogs();
		}

		/// 開いたメニューの項目が選ばれた。
		// SAFETY: 項目に登録した引数一個のセレクター。メインスレッドの呼び出し中だけ借りる。
		#[unsafe(method(ruvoDialogChosen:))]
		fn dialog_chosen(&self, item: &NSMenuItem) {
			self.ivars().chosen.set(usize::try_from(item.tag()).ok());
		}

		/// 重ねた AppKit の部品が動いた。
		// SAFETY: 部品に登録した引数一個のセレクター。メインスレッドの呼び出し中だけ借りる。
		#[unsafe(method(ruvoControlChanged:))]
		fn control_changed(&self, sender: &objc2::runtime::AnyObject) {
			self.control_moved(sender, Cause::Action);
		}

		/// 重ねた入力欄の文字が変わった。
		// SAFETY: 欄の代理として呼ばれる、引数一個のセレクター。以下も同じ。
		#[unsafe(method(controlTextDidChange:))]
		fn field_typed(&self, notification: &NSNotification) {
			self.field_changed(notification, Cause::Typing);
		}

		/// 重ねた入力欄の候補が選ばれた。
		#[unsafe(method(comboBoxSelectionDidChange:))]
		fn field_picked(&self, notification: &NSNotification) {
			self.field_changed(notification, Cause::Picked);
		}

		/// 画面更新に合わせて1回描く。
		#[unsafe(method(tick:))]
		fn tick(&self, _link: &CADisplayLink) {
			self.draw();
		}

		/// 倍率の違うディスプレイへ移った。
		#[unsafe(method(viewDidChangeBackingProperties))]
		fn backing_changed(&self) {
			// SAFETY: 引数も戻り値もない、親クラスのメソッドを呼ぶ。
			let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
			self.update_viewport();
		}

		/// ライトモードとダークモードが切り替わった。
		#[unsafe(method(viewDidChangeEffectiveAppearance))]
		fn appearance_changed(&self) {
			// SAFETY: 引数も戻り値もない、親クラスのメソッドを呼ぶ。
			let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
			self.update_viewport();
		}

		/// 「視差効果を減らす」か「コントラストを上げる」の設定が変わった。
		#[unsafe(method(settingsChanged:))]
		fn settings_changed(&self, _notification: &NSNotification) {
			self.update_viewport();
		}
	}

	/// macOS だけの機能からの知らせ。
	#[cfg(feature = "mac")]
	impl HostView {
		/// 預かった呼び出しを実行する番が来た。
		#[unsafe(method(ruvoRunFeatures))]
		fn features_due(&self) {
			self.run_features();
		}

		/// Dock のメニューの項目が選ばれた。
		// SAFETY: 項目に登録した引数一個のセレクター。以下も同じ。
		#[unsafe(method(ruvoDockChosen:))]
		fn dock_item_chosen(&self, item: &NSMenuItem) {
			self.dock_chosen(item);
		}

		/// メニューバーの項目のメニューが選ばれた。
		#[unsafe(method(ruvoStatusChosen:))]
		fn status_item_chosen(&self, item: &NSMenuItem) {
			self.status_chosen(item);
		}

		/// メニューのない、メニューバーの項目が押された。
		#[unsafe(method(ruvoStatusPressed:))]
		fn status_pressed(&self, _sender: &AnyObject) {
			self.show_window();
			self.emit_feature("menuBarPress", &serde_json::Value::Null);
		}

		/// 利用者がシステムの色を変えた。
		#[unsafe(method(ruvoColorsChanged:))]
		fn colors_changed(&self, _notification: &NSNotification) {
			self.accent_changed();
		}

		/// 色のパネルで色が選ばれた。
		#[unsafe(method(ruvoColorChosen:))]
		fn panel_color_chosen(&self, _sender: &AnyObject) {
			self.color_chosen();
		}

		/// 書体のパネルで書体が選ばれた。
		#[unsafe(method(ruvoFontChosen:))]
		fn panel_font_chosen(&self, manager: &objc2_app_kit::NSFontManager) {
			self.font_chosen(manager);
		}
	}

	/// 支援技術からの問い合わせ。
	impl HostView {
		/// キーボードでフォーカスを移したときに、読み上げの位置を追従させる。
		#[unsafe(method_id(accessibilityFocusedUIElement))]
		fn accessibility_focused_element(&self) -> Option<Retained<AnyObject>> {
			Some(self.focused_element())
		}
	}

	/// マウスとホイール。
	impl HostView {
		/// 左ボタンを押した。
		#[unsafe(method(mouseDown:))]
		fn mouse_down(&self, event: &NSEvent) {
			self.press(event);
		}

		/// 右ボタンを押した。
		#[unsafe(method(rightMouseDown:))]
		fn right_mouse_down(&self, event: &NSEvent) {
			self.press(event);
		}

		/// そのほかのボタンを押した。
		#[unsafe(method(otherMouseDown:))]
		fn other_mouse_down(&self, event: &NSEvent) {
			self.press(event);
		}

		/// 左ボタンを離した。
		#[unsafe(method(mouseUp:))]
		fn mouse_up(&self, event: &NSEvent) {
			self.release(event);
		}

		/// 右ボタンを離した。
		#[unsafe(method(rightMouseUp:))]
		fn right_mouse_up(&self, event: &NSEvent) {
			self.release(event);
		}

		/// そのほかのボタンを離した。
		#[unsafe(method(otherMouseUp:))]
		fn other_mouse_up(&self, event: &NSEvent) {
			self.release(event);
		}

		/// 何も押さずに動かした。
		#[unsafe(method(mouseMoved:))]
		fn mouse_moved(&self, event: &NSEvent) {
			self.pointer(event, PointerPhase::Move);
		}

		/// 左ボタンを押しながら動かした。
		#[unsafe(method(mouseDragged:))]
		fn mouse_dragged(&self, event: &NSEvent) {
			self.pointer(event, PointerPhase::Move);
		}

		/// 右ボタンを押しながら動かした。
		#[unsafe(method(rightMouseDragged:))]
		fn right_mouse_dragged(&self, event: &NSEvent) {
			self.pointer(event, PointerPhase::Move);
		}

		/// そのほかのボタンを押しながら動かした。
		#[unsafe(method(otherMouseDragged:))]
		fn other_mouse_dragged(&self, event: &NSEvent) {
			self.pointer(event, PointerPhase::Move);
		}

		/// ウィンドウの中に入った。
		#[unsafe(method(mouseEntered:))]
		fn mouse_entered(&self, event: &NSEvent) {
			self.pointer(event, PointerPhase::Move);
		}

		/// ウィンドウの外に出た。押している間は、離すまで追い続ける。
		#[unsafe(method(mouseExited:))]
		fn mouse_exited(&self, event: &NSEvent) {
			if !self.ivars().buttons.borrow().is_held() {
				self.pointer(event, PointerPhase::Leave);
			}
		}

		/// カーソルの形を AppKit が決めようとした。Engine が決めた形に戻す。
		#[unsafe(method(cursorUpdate:))]
		fn cursor_update(&self, _event: &NSEvent) {
			cursor::native(self.ivars().cursor.get()).set();
		}

		/// ホイールかトラックパッドでスクロールした。
		#[unsafe(method(scrollWheel:))]
		fn scroll_wheel(&self, event: &NSEvent) {
			self.wheel(event);
		}

		/// トラックパッドで拡大か縮小をした。
		#[unsafe(method(magnifyWithEvent:))]
		fn magnify(&self, event: &NSEvent) {
			self.gesture(event, 1.0 + event.magnification() as f32, 0.0);
		}

		/// トラックパッドで回転した。AppKit は反時計回りを正とする。
		#[unsafe(method(rotateWithEvent:))]
		fn rotate(&self, event: &NSEvent) {
			self.gesture(event, 1.0, -event.rotation());
		}
	}

	/// キーボードと編集メニュー。
	impl HostView {
		/// Command との組み合わせを、メニューより先にアプリへ渡す。
		#[unsafe(method(performKeyEquivalent:))]
		fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			self.key_equivalent(event)
				|| unsafe { msg_send![super(self), performKeyEquivalent: event] }
		}

		/// キーを押した。
		#[unsafe(method(keyDown:))]
		fn key_down(&self, event: &NSEvent) {
			self.press_key(event);
		}

		/// キーを離した。
		#[unsafe(method(keyUp:))]
		fn key_up(&self, event: &NSEvent) {
			self.release_key(event);
		}

		/// 修飾キーを押したか離した。
		#[unsafe(method(flagsChanged:))]
		fn flags_changed(&self, event: &NSEvent) {
			self.change_modifier(event);
		}

		/// アプリが加えたメニューの項目を選んだ。
		#[unsafe(method(selectAppMenuItem:))]
		fn select_app_menu_item(&self, item: &NSMenuItem) {
			if let Ok(id) = u32::try_from(item.tag()) {
				self.drive(move |host| host.engine.select_menu(id));
			}
		}

		/// 直前の編集を元に戻す。
		#[unsafe(method(undo:))]
		fn undo(&self, _sender: Option<&AnyObject>) {
			self.edit(EditCommand::Undo);
		}

		/// 元に戻した編集をやり直す。
		#[unsafe(method(redo:))]
		fn redo(&self, _sender: Option<&AnyObject>) {
			self.edit(EditCommand::Redo);
		}

		/// 選択中の文字を切り取る。
		#[unsafe(method(cut:))]
		fn cut(&self, _sender: Option<&AnyObject>) {
			self.edit(EditCommand::Cut);
		}

		/// 選択中の文字をコピーする。
		#[unsafe(method(copy:))]
		fn copy(&self, _sender: Option<&AnyObject>) {
			self.edit(EditCommand::Copy);
		}

		/// クリップボードの文字を入れる。
		#[unsafe(method(paste:))]
		fn paste(&self, _sender: Option<&AnyObject>) {
			self.edit(EditCommand::Paste);
		}

		/// すべての文字を選ぶ。
		#[unsafe(method(selectAll:))]
		fn select_all(&self, _sender: Option<&AnyObject>) {
			self.edit(EditCommand::SelectAll);
		}
	}

	unsafe impl NSObjectProtocol for HostView {}

	unsafe impl NSMenuItemValidation for HostView {
		/// メニューを開くときとキーを押したときに、項目を使えるかを返す。
		#[unsafe(method(validateMenuItem:))]
		fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
			match item.action() {
				Some(action) if action == sel!(undo:) => self.can_undo(),
				Some(action) if action == sel!(redo:) => self.can_redo(),
				_ => true,
			}
		}
	}

	unsafe impl NSTextInputClient for HostView {
		/// 確定した文字を入れる。範囲があれば、そこを置き換える。
		#[unsafe(method(insertText:replacementRange:))]
		fn insert_text(&self, string: &AnyObject, replacement: NSRange) {
			self.commit_text(string, replacement);
		}

		/// AppKit のキー割り当てが決めた編集のコマンドを行う。
		#[unsafe(method(doCommandBySelector:))]
		fn do_command(&self, selector: Sel) {
			self.run_command(selector);
		}

		/// 変換中の文字を差し替える。`selected` は変換中の文字の先頭から数える。
		#[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
		fn set_marked_text(&self, string: &AnyObject, selected: NSRange, replacement: NSRange) {
			self.compose_text(string, selected, replacement);
		}

		/// 変換中の文字を確定する。
		#[unsafe(method(unmarkText))]
		fn unmark_text(&self) {
			self.finish_marked_text();
		}

		/// 選択範囲を返す。
		#[unsafe(method(selectedRange))]
		fn selected_range(&self) -> NSRange {
			on_panic!(super::text_client::NO_RANGE);
			self.selection()
		}

		/// 変換中の範囲を返す。
		#[unsafe(method(markedRange))]
		fn marked_range(&self) -> NSRange {
			on_panic!(super::text_client::NO_RANGE);
			self.composing()
		}

		/// 変換中かを返す。
		#[unsafe(method(hasMarkedText))]
		fn has_marked_text(&self) -> bool {
			self.is_composing()
		}

		/// 範囲の文字を返す。再変換などに使われる。
		#[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
		fn attributed_substring(
			&self,
			range: NSRange,
			actual: NSRangePointer,
		) -> Option<Retained<NSAttributedString>> {
			self.substring(range, actual)
		}

		/// 変換中の文字の書式。Engine が描くため、何も受け取らない。
		#[unsafe(method_id(validAttributesForMarkedText))]
		fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
			NSArray::new()
		}

		/// 範囲の先頭の矩形を、画面全体の座標で返す。変換候補の表示位置に使われる。
		#[unsafe(method(firstRectForCharacterRange:actualRange:))]
		fn first_rect(&self, range: NSRange, actual: NSRangePointer) -> NSRect {
			self.screen_rect(range, actual)
		}

		/// 画面全体の座標にある文字の位置を返す。
		#[unsafe(method(characterIndexForPoint:))]
		fn character_index(&self, point: NSPoint) -> NSUInteger {
			on_panic!(super::text_client::NO_RANGE.location);
			self.index_at_screen(point)
		}
	}
);

impl HostView {
	/// 作成する。Engine は [`HostView::start`] で作る。
	pub fn new(frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
		let this = Self::alloc(mtm).set_ivars(Ivars {
			events: Default::default(),
			#[cfg(feature = "development")]
			link: RefCell::new(None),
			display_link: RefCell::new(None),
			frame_timer: RefCell::new(None),
			wake: RefCell::new(None),
			redraw: Cell::new(false),
			lifecycle: Cell::new(Lifecycle::Active),
			viewport: Cell::new(None),
			pressure: RefCell::default(),
			image: RefCell::new(None),
			cursor: Cell::new(Cursor::Default),
			buttons: RefCell::default(),
			keyboard: RefCell::default(),
			sent_key: Cell::new(f64::NAN),
			input: Cell::new(None),
			marked: Cell::new(false),
			accessibility: RefCell::default(),
			status: RefCell::new(None),
			window: RefCell::default(),
			next_window: RefCell::new(None),
			#[cfg(feature = "camera")]
			capture: RefCell::default(),
			menus: RefCell::default(),
			#[cfg(feature = "mac")]
			features: RefCell::default(),
			overlays: RefCell::default(),
			typing_control: Cell::new(None),
			dialog: RefCell::new(None),
			waiting_dialogs: RefCell::default(),
			chosen: Cell::new(None),
			shown: Cell::new(false),
			#[cfg(feature = "share")]
			share: RefCell::new(None),
			#[cfg(feature = "picker")]
			picker: RefCell::new(None),
		});
		// SAFETY: NSView の initWithFrame: の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

		this.setWantsLayer(true);
		let options = NSTrackingAreaOptions::MouseMoved
			| NSTrackingAreaOptions::MouseEnteredAndExited
			| NSTrackingAreaOptions::CursorUpdate
			| NSTrackingAreaOptions::ActiveInKeyWindow
			// 大きさが変わっても、常に見えている範囲の全体を対象にする。
			| NSTrackingAreaOptions::InVisibleRect;
		// SAFETY: 持ち主は、対象のイベントのメソッドをすべて実装している。領域は持ち主を
		// 保持せず、ビューと一緒に破棄される。
		let area = unsafe {
			NSTrackingArea::initWithRect_options_owner_userInfo(
				NSTrackingArea::alloc(),
				NSRect::ZERO,
				options,
				Some(&this),
				None,
			)
		};

		this.addTrackingArea(&area);
		this
	}

	/// 画面の状態が変わっていれば Engine に伝える。
	fn update_viewport(&self) {
		let Some(viewport) = self.read_viewport() else {
			return;
		};

		if self.ivars().viewport.replace(Some(viewport)) != Some(viewport) {
			self.drive(move |host| host.engine.handle(Event::Viewport(viewport)));
		}
	}

	/// 大きさが変わった。次の画面更新を待つと前の画面が伸びて見えるので、すぐに描く。
	pub fn resized(&self) {
		self.update_viewport();

		if self.ivars().lifecycle.get() != Lifecycle::Background {
			self.draw();
		}
	}

	/// OS のメモリ不足の知らせを Engine に伝える。
	pub(super) fn release_memory(&self) {
		self.drive(Host::release_memory);
	}

	/// アプリの状態を伝える。見えない間は描画を止めるが、更新は受け取り続ける。
	pub fn lifecycle(&self, state: Lifecycle) {
		if self.ivars().lifecycle.replace(state) != state {
			self.drive(move |host| {
				host.engine.handle(Event::Lifecycle(state));

				if state == Lifecycle::Background {
					host.release_drawing_buffers();
				}
			});
		}
	}
}
