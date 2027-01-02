//! 画面全体を管理する。
//!
//! 主な機能
//! - Engine の作成と終了
//! - 画面の大きさ、セーフエリア、回転、キーボード、配色の変化の通知
//! - 前面と背面の切り替え、メモリ警告
//! - タッチと物理キーボードの受け取り

use std::cell::{Cell, OnceCell, RefCell};
#[cfg(feature = "development")]
use std::rc::Rc;

use dispatch2::{DispatchQueue, DispatchRetained};
#[cfg(any(feature = "notifications", feature = "native"))]
use objc2::Message;
use objc2::rc::Retained;
#[cfg(any(feature = "notifications", feature = "native"))]
use objc2::rc::Weak;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSNotification, NSObjectProtocol, NSSet, NSTimer};
use objc2_quartz_core::CADisplayLink;
use objc2_ui_kit::{
	UIEvent, UIGestureRecognizer, UIGestureRecognizerDelegate, UIInterfaceOrientationMask, UIPress,
	UIPressesEvent, UIStatusBarStyle, UITouch, UITraitCollection, UITraitEnvironment, UIView,
	UIViewAutoresizing, UIViewController,
};
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_engine::EditCommand;
use ruvo_platform::{Event, Lifecycle, PointerPhase, ScreenOptions, Viewport};
use ruvo_shell_ios::pointers::Pointers;

use super::host::Host;
use super::keyboard;
use super::selection::Selection;
use super::text_view::TextView;

/// [`RootController`] が持つ状態。
pub struct Ivars {
	/// 画面の大きさが決まるまでは空。
	pub events: ruvo_host_apple::Events<RootController, Host>,
	/// OS の起動画面から最初の描画まで表示する、入力を受けない子画面。
	#[cfg(not(feature = "development"))]
	pub(super) launch: RefCell<Option<Retained<UIViewController>>>,
	/// 起動画面を Core Animation に渡したことを一度だけ受け取る。
	#[cfg(not(feature = "development"))]
	pub(super) launch_update: RefCell<Option<Retained<objc2_ui_kit::UIUpdateLink>>>,
	/// 描画面の上で動かすレイヤー。Engine を借りていないときだけ取り付ける。
	pub(super) moving: RefCell<Option<super::moving::Moving>>,
	#[cfg(feature = "development")]
	pub link: RefCell<Option<Rc<DevLink>>>,
	pub display_link: RefCell<Option<Retained<CADisplayLink>>>,
	/// 次の画面更新を予約したか。連続する描画の間は時計を止めない。
	pub(super) frame_requested: Cell<bool>,
	/// 処理が途中で失敗し、全部の面を描き直す必要があるか。
	pub(super) redraw: Cell<bool>,
	/// 終了の処理を済ませたか。遅れて届いた通知で、もう一度起動しない。
	pub(super) closed: Cell<bool>,
	pub wake: RefCell<Option<Retained<NSTimer>>>,
	pub lifecycle: Cell<Lifecycle>,
	/// Engine を作る前に届いたリンク。
	pub links: RefCell<Vec<String>>,
	pub pointers: RefCell<Pointers>,
	pub(super) back: OnceCell<super::back::Back>,
	/// OS のアニメーションで進めている画面の移り変わり。
	pub(super) transition: RefCell<Option<super::transition::Transition>>,
	/// 下から順に保持する標準シート。最後の一枚だけが描画面を所有する。
	pub(super) sheets: RefCell<Vec<super::sheet::Sheet>>,
	/// 受け付けた撮影。許可待ちの間か、OS の画面が開いている間だけ持つ。
	#[cfg(feature = "camera")]
	pub capture: RefCell<Option<super::camera::Capture>>,
	/// 開いている共有画面。
	#[cfg(feature = "share")]
	pub share: RefCell<Option<super::share::Sharing>>,
	#[cfg(feature = "picker")]
	pub picker: RefCell<Option<super::picker::Picking>>,
	/// 画像を1枚ずつ展開する場所。最初の画像で作る。
	pub decoder: OnceCell<DispatchRetained<DispatchQueue>>,
	/// 表示した文字の選択と、そのつまみ。
	pub selection: Selection,
	/// 描画面の上に重ねた表示。
	pub overlays: RefCell<super::overlay::OverlayViews>,
	/// 重ねた部品の上から始めた指。
	pub control_drag: super::control::ControlDrag,
	/// 重ねた検索欄を編集しているか。
	pub typing: Cell<bool>,
	/// 開いている警告、操作の一覧、メニュー。
	pub(super) dialog: RefCell<Option<super::dialog::Open>>,
	/// 選択を伝え終え、閉じる動きの間だけ残している一時ボタン。
	pub(super) retiring: RefCell<Vec<Retained<super::menu::MenuButton>>>,
	/// アプリが選んだ画面の設定と、UIKit に反映済みの設定。
	pub screen: Cell<ScreenOptions>,
	pub applied_screen: Cell<ScreenOptions>,
	/// 最後に通知されたキーボードの位置。画面全体の座標で表す。
	pub keyboard: Cell<CGRect>,
	/// 最後に Engine へ渡した画面の状態。
	pub viewport: Cell<Option<Viewport>>,
	text_view: OnceCell<Retained<TextView>>,
}

ruvo_host_apple::guarded_class!(
	/// ウィンドウの中身を1枚の描画面として管理する。
	// SAFETY: 上書きするメソッドでは、UIKit の求めに従い super を呼ぶ。Drop はない。
	#[unsafe(super(UIViewController))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	pub struct RootController;

	impl RootController {
		/// 描画と文字入力を受け持つビューを、画面の中身にする。
		#[unsafe(method(loadView))]
		fn load_view(&self) {
			// UITextInput を実装するビューは UIKit が入力欄として扱うため、
			// 画面の読み上げ要素は同じ寸法の親ビューから公開する。
			let container = UIView::new(self.mtm());
			let canvas = self.text_view();
			canvas.setFrame(container.bounds());
			canvas.setAutoresizingMask(
				UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
			);
			container.addSubview(canvas);
			self.setView(Some(&container));
			#[cfg(not(feature = "development"))]
			self.show_launch(&container);
			self.watch_indirect_input();
			self.watch_control_drags();
			self.observe_notifications();
		}

		/// 大きさが変わった。回転や画面分割でも呼ばれる。
		#[unsafe(method(viewDidLayoutSubviews))]
		fn did_layout(&self) {
			// SAFETY: 引数も戻り値もない、親クラスのメソッドを呼ぶ。
			let _: () = unsafe { msg_send![super(self), viewDidLayoutSubviews] };
			self.text_view().layout_status();
			self.update_viewport();
		}

		/// セーフエリアが変わった。
		#[unsafe(method(viewSafeAreaInsetsDidChange))]
		fn safe_area_changed(&self) {
			// SAFETY: 引数も戻り値もない、親クラスのメソッドを呼ぶ。
			let _: () = unsafe { msg_send![super(self), viewSafeAreaInsetsDidChange] };
			self.text_view().layout_status();
			self.update_viewport();
		}

		/// ステータスバーを隠すか。指定がなければ、横向きの iPhone で隠すなど OS の規則に従う。
		#[unsafe(method(prefersStatusBarHidden))]
		fn hides_status_bar(&self) -> bool {
			if self.ivars().screen.get().status_bar_hidden {
				return true;
			}

			// SAFETY: 引数がなく真偽値を返す、親クラスのメソッドを呼ぶ。
			unsafe { msg_send![super(self), prefersStatusBarHidden] }
		}

		/// ステータスバーの文字の色を返す。
		#[unsafe(method(preferredStatusBarStyle))]
		fn status_bar_style(&self) -> UIStatusBarStyle {
			on_panic!(UIStatusBarStyle::Default);
			super::screen::status_bar_style(self.ivars().screen.get())
		}

		/// 回転できる向きを返す。指定がなければ、機種ごとの OS の規則に従う。
		#[unsafe(method(supportedInterfaceOrientations))]
		fn supported_orientations(&self) -> UIInterfaceOrientationMask {
			on_panic!(UIInterfaceOrientationMask::All);
			super::screen::orientations(self.ivars().screen.get()).unwrap_or_else(|| {
				// SAFETY: 引数がなく同じ型を返す、親クラスのメソッドを呼ぶ。
				unsafe { msg_send![super(self), supportedInterfaceOrientations] }
			})
		}

		/// 物理キーボードの入力を受けられるようにする。
		#[unsafe(method(canBecomeFirstResponder))]
		fn can_become_first_responder(&self) -> bool {
			true
		}

		/// 命令を使えるかを返す。選んだ文字がなければ、コピーをメニューに出さない。
		#[unsafe(method(canPerformAction:withSender:))]
		fn can_perform(&self, action: Sel, sender: Option<&AnyObject>) -> bool {
			let is_copy = action == sel!(copy:);

			// 編集中の欄が断った命令を、欄の外の文字に使わない。
			if (is_copy || action == sel!(selectAll:)) && self.text_view().is_editing() {
				return false;
			}

			if is_copy {
				return self.ivars().selection.area.get().is_some();
			}

			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			unsafe { msg_send![super(self), canPerformAction: action, withSender: sender] }
		}

		/// 選んだ文字を写す。物理キーボードの Command + C からも呼ばれる。
		#[unsafe(method(copy:))]
		fn copy(&self, _sender: Option<&AnyObject>) {
			self.edit_selection(EditCommand::Copy);
		}

		/// 表示した文字をすべて選ぶ。
		#[unsafe(method(selectAll:))]
		fn select_all(&self, _sender: Option<&AnyObject>) {
			self.edit_selection(EditCommand::SelectAll);
		}

		/// 選択が落ち着いたので、メニューを出す。
		#[unsafe(method(ruvoShowMenu))]
		fn menu_due(&self) {
			self.show_menu();
		}

		/// 表示し終えた。撮影画面などから戻ったときは、編集中の欄に入力先を返す。
		#[unsafe(method(viewDidAppear:))]
		fn did_appear(&self, animated: bool) {
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			let _: () = unsafe { msg_send![super(self), viewDidAppear: animated] };

			// 重ねた検索欄には、UIKit が入力先を戻している。
			if !self.ivars().typing.get() {
				self.restore_input();
			}
		}

		/// メモリが足りない。
		#[unsafe(method(didReceiveMemoryWarning))]
		fn memory_warning(&self) {
			// SAFETY: 引数も戻り値もない、親クラスのメソッドを呼ぶ。
			let _: () = unsafe { msg_send![super(self), didReceiveMemoryWarning] };
			self.drive(Host::release_memory);
		}

		/// 画面更新に合わせて1回描く。続きが必要なら、Engine の依頼で再び動き出す。
		#[unsafe(method(tick:))]
		fn tick(&self, link: &CADisplayLink) {
			if super::trace::enabled() {
				super::trace::log(format_args!(
					"tick at={:.6} target={:.6}",
					link.timestamp(),
					link.targetTimestamp()
				));
			}

			self.ivars().events.draw(self, Self::draw);
		}

		/// 端からの移動を、登録元の UIKit 認識器から受け取る。
		// SAFETY: ターゲットに登録した引数一個のセレクター。認識器はビューが保持し、
		// メインスレッドの呼び出し中だけ借用する。呼び出し先も同じスレッドに限る。
		#[unsafe(method(ruvoBack:))]
		fn back_changed(&self, pan: &objc2_ui_kit::UIScreenEdgePanGestureRecognizer) {
			self.finish_back(pan);
		}

		/// トラックパッドかホイールで動かした。
		// SAFETY: 登録した認識器の型に合わせた引数一個のセレクター。メインスレッドの
		// 呼び出し中だけ借りる。
		#[unsafe(method(ruvoScroll:))]
		fn scroll_changed(&self, pan: &objc2_ui_kit::UIPanGestureRecognizer) {
			self.scrolled(pan);
		}

		/// ポインターを重ねた、動かした、外した。
		// SAFETY: ruvoScroll: と同じ。
		#[unsafe(method(ruvoHover:))]
		fn hover_changed(&self, hover: &objc2_ui_kit::UIHoverGestureRecognizer) {
			self.hovered(hover);
		}

		/// 重ねた OS の部品の値が変わった。
		// SAFETY: 登録した UIControl の操作に合わせた引数一個のセレクター。メインスレッドの
		// 呼び出し中だけ借りる。
		#[unsafe(method(ruvoControlChanged:))]
		fn control_changed(&self, sender: &AnyObject) {
			self.control_moved(sender, super::control::Moment::Changed);
		}

		/// 重ねたスライダーに触れた。
		// SAFETY: ruvoControlChanged: と同じ。
		#[unsafe(method(ruvoControlBegan:))]
		fn control_began(&self, sender: &AnyObject) {
			self.control_moved(sender, super::control::Moment::Began);
		}

		/// 重ねたスライダーから指を離した。
		// SAFETY: ruvoControlChanged: と同じ。
		#[unsafe(method(ruvoControlEnded:))]
		fn control_ended(&self, sender: &AnyObject) {
			self.control_moved(sender, super::control::Moment::Ended);
		}

		/// 重ねたスライダーを押した。
		// SAFETY: ruvoScroll: と同じ。
		#[unsafe(method(ruvoSliderTap:))]
		fn slider_tapped(&self, tap: &objc2_ui_kit::UITapGestureRecognizer) {
			self.move_slider(tap);
		}

		/// 重ねた部品の上から始めた指を、後ろの操作に使う。
		// SAFETY: ruvoScroll: と同じ。
		#[unsafe(method(ruvoControlDrag:))]
		fn control_drag_changed(&self, pan: &objc2_ui_kit::UIPanGestureRecognizer) {
			self.control_dragged(pan);
		}

		/// キーボードが現れる、消える、大きさを変える。
		#[unsafe(method(keyboardWillChangeFrame:))]
		fn keyboard_changed(&self, notification: &NSNotification) {
			self.ivars().keyboard.set(super::viewport::keyboard_frame(notification));
			self.update_viewport();
		}

		/// 視差効果、コントラスト、文字の大きさのどれかの設定が変わった。
		#[unsafe(method(accessibilityChanged:))]
		fn accessibility_changed(&self, _notification: &NSNotification) {
			self.update_viewport();
		}

		/// 指が触れた。
		#[unsafe(method(touchesBegan:withEvent:))]
		fn touches_began(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.touches(touches, event, PointerPhase::Down);
		}

		/// 指が動いた。
		#[unsafe(method(touchesMoved:withEvent:))]
		fn touches_moved(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.touches(touches, event, PointerPhase::Move);
		}

		/// 指が離れた。
		#[unsafe(method(touchesEnded:withEvent:))]
		fn touches_ended(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.touches(touches, event, PointerPhase::Up);
		}

		/// 着信やシステムのジェスチャーに取られた。
		#[unsafe(method(touchesCancelled:withEvent:))]
		fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.touches(touches, event, PointerPhase::Cancel);
		}

		/// キーが押された。
		#[unsafe(method(pressesBegan:withEvent:))]
		fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
			self.keys(presses, true);
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
		}

		/// キーが離された。
		#[unsafe(method(pressesEnded:withEvent:))]
		fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
			self.keys(presses, false);
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			let _: () = unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] };
		}

		/// キー入力が中断された。押されたままにならないよう、離されたとみなす。
		#[unsafe(method(pressesCancelled:withEvent:))]
		fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
			self.keys(presses, false);
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			let _: () =
				unsafe { msg_send![super(self), pressesCancelled: presses, withEvent: event] };
		}
	}

	unsafe impl NSObjectProtocol for RootController {}

	// SAFETY: 引数の型は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UIGestureRecognizerDelegate for RootController {
		/// 動き始めた指を認識してよいか。
		#[unsafe(method(gestureRecognizerShouldBegin:))]
		fn should_begin(&self, recognizer: &UIGestureRecognizer) -> bool {
			self.begins_gesture(recognizer)
		}

		/// 認識器にこの指を見せるか。
		#[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
		fn should_receive(&self, recognizer: &UIGestureRecognizer, touch: &UITouch) -> bool {
			self.receives_touch(recognizer, touch)
		}

		/// 別の認識器が失敗するまで待つか。
		#[unsafe(method(gestureRecognizer:shouldRequireFailureOfGestureRecognizer:))]
		fn should_wait(&self, recognizer: &UIGestureRecognizer, other: &UIGestureRecognizer) -> bool {
			self.waits_for(recognizer, other)
		}

		/// 二つの認識器が同時に働いてよいか。
		#[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
		fn recognizes_together(
			&self,
			recognizer: &UIGestureRecognizer,
			other: &UIGestureRecognizer,
		) -> bool {
			self.recognizes_both(recognizer, other)
		}
	}

	unsafe impl UITraitEnvironment for RootController {
		/// 配色や倍率が変わった。
		#[unsafe(method(traitCollectionDidChange:))]
		fn traits_changed(&self, previous: Option<&UITraitCollection>) {
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			let _: () = unsafe { msg_send![super(self), traitCollectionDidChange: previous] };
			self.update_viewport();
		}
	}
);

impl RootController {
	/// 作成する。Engine は画面の大きさが決まってから作る。
	pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
		let this = Self::alloc(mtm).set_ivars(Ivars {
			events: Default::default(),
			#[cfg(not(feature = "development"))]
			launch: RefCell::default(),
			#[cfg(not(feature = "development"))]
			launch_update: RefCell::default(),
			moving: RefCell::default(),
			#[cfg(feature = "development")]
			link: RefCell::new(None),
			display_link: RefCell::new(None),
			frame_requested: Cell::new(false),
			redraw: Cell::new(false),
			closed: Cell::new(false),
			wake: RefCell::new(None),
			lifecycle: Cell::new(Lifecycle::Inactive),
			links: RefCell::default(),
			pointers: RefCell::default(),
			back: OnceCell::new(),
			transition: RefCell::default(),
			sheets: RefCell::default(),
			#[cfg(feature = "camera")]
			capture: RefCell::new(None),
			#[cfg(feature = "share")]
			share: RefCell::new(None),
			#[cfg(feature = "picker")]
			picker: RefCell::new(None),
			decoder: OnceCell::new(),
			selection: Selection::default(),
			overlays: RefCell::default(),
			control_drag: Default::default(),
			typing: Cell::new(false),
			dialog: RefCell::new(None),
			retiring: RefCell::default(),
			screen: Cell::default(),
			applied_screen: Cell::default(),
			keyboard: Cell::new(CGRect::ZERO),
			viewport: Cell::new(None),
			text_view: OnceCell::new(),
		});

		// SAFETY: UIViewController の init の形と一致する。
		unsafe { msg_send![super(this), init] }
	}

	/// 描画と文字入力を受け持つビューを返す。
	pub fn text_view(&self) -> &Retained<TextView> {
		self.ivars()
			.text_view
			.get_or_init(|| TextView::new(self, self.mtm()))
	}

	/// 編集中の欄か、物理キーボードの受け手に入力先を返す。
	pub fn restore_input(&self) {
		if self.text_view().canBecomeFirstResponder() {
			self.text_view().show_keyboard();
		} else {
			self.becomeFirstResponder();
		}
	}

	/// 物理キーの状態を Engine に渡す。
	fn keys(&self, presses: &NSSet<UIPress>, down: bool) {
		let events = keyboard::events(presses, down, self.mtm());

		self.in_order(move |screen| {
			screen.text_view().track_enter(&events);
			screen.drive_now(|host| {
				for event in events {
					let is_enter = event.down && event.code == "Enter";
					let used = host.engine.handle(Event::Key(event));

					if is_enter {
						screen.text_view().ivars().enter_used.set(used);
					}
				}
			});
		});
	}

	/// アプリを開いたリンクを受け取る。Engine がなければ、作った後に [`Self::flush_links`] で渡す。
	pub fn open_link(&self, url: String) {
		self.ivars().links.borrow_mut().push(url);
		self.flush_links();
	}

	/// 通知が押されたら Engine に渡せるようにする。
	#[cfg(feature = "notifications")]
	pub fn watch_notifications(&self) {
		let screen = Weak::from_retained(&self.retain());

		ruvo_notifications_apple::set_wake(
			self.mtm(),
			Box::new(move || {
				if let Some(screen) = screen.load() {
					screen.flush_notifications();
				}
			}),
		);
	}

	/// センサーや購入の更新など、OS 固有の機能が続けて届ける値を Engine に渡す。
	#[cfg(feature = "native")]
	pub fn watch_native(&self) {
		let screen = Weak::from_retained(&self.retain());

		ruvo_native_apple::listen(move |module, name, data| {
			if let Some(screen) = screen.load() {
				screen.native_event(module, name, data);
			}
		});
	}

	/// 値を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "native")]
	fn native_event(&self, module: &str, name: &str, data: &str) {
		let (module, name, data) = (module.to_owned(), name.to_owned(), data.to_owned());

		self.drive(move |host| host.engine.native_event(&module, &name, &data));
	}

	/// 押された通知を Engine に渡す。Engine がなければ、作った後にもう一度呼ぶ。
	#[cfg(feature = "notifications")]
	pub fn flush_notifications(&self) {
		if !self.ivars().events.ready() {
			return;
		}

		for (id, link) in ruvo_notifications_apple::take_pressed(self.mtm()) {
			self.drive(move |host| {
				host.engine
					.open_notification(id.as_deref(), link.as_deref())
			});
		}
	}

	/// 届いているリンクを順番に Engine へ渡す。
	pub fn flush_links(&self) {
		if !self.ivars().events.ready() {
			return;
		}

		for url in self.ivars().links.take() {
			self.drive(move |host| {
				host.engine.open_link(&url);
			});
		}
	}

	/// アプリの状態を伝え、背面では通信と描画を止める。
	pub fn lifecycle(&self, state: Lifecycle) {
		let previous = self.ivars().lifecycle.replace(state);

		if previous == state {
			return;
		}

		#[cfg(feature = "development")]
		let link = self.ivars().link.borrow().clone();

		if state == Lifecycle::Background {
			// 背面に移ると画面更新が止まる。起動途中ならその通知を待たずに続ける。
			#[cfg(not(feature = "development"))]
			self.start_after_launch();
			#[cfg(feature = "development")]
			if let Some(link) = link {
				link.pause();
			}

			if let Some(display_link) = &*self.ivars().display_link.borrow() {
				display_link.setPaused(true);
			}

			self.drive(Host::release_drawing_buffers);
		} else if previous == Lifecycle::Background {
			#[cfg(feature = "development")]
			if let Some(link) = link {
				link.resume();
			}

			// 背面にいる間に見送った描画を行う。
			self.request_frame();
		}

		self.send(Event::Lifecycle(state));
		self.send(Event::WindowFocus(state == Lifecycle::Active));
	}

	/// 通信、タイマー、描画を止め、Engine を破棄する。
	///
	/// CADisplayLink はこのオブジェクトを保持するので、止めないと解放されない。
	pub fn shut_down(&self) {
		self.in_order(Self::stop);
	}

	/// 先に届いた入力と表示の反映を終えてから、タイマーと画面を解放する。
	fn stop(&self) {
		self.ivars().closed.set(true);
		#[cfg(not(feature = "development"))]
		if let Some(update) = self.ivars().launch_update.take() {
			update.setEnabled(false);
		}

		#[cfg(feature = "camera")]
		self.abandon_camera();

		#[cfg(feature = "share")]
		self.abandon_share();

		#[cfg(feature = "picker")]
		self.abandon_picker();

		if let Some(link) = self.ivars().display_link.take() {
			link.invalidate();
		}

		if let Some(timer) = self.ivars().wake.take() {
			timer.invalidate();
		}

		self.cancel_menu();
		self.ivars().screen.take();
		self.apply_screen();

		#[cfg(feature = "development")]
		self.ivars().link.take();
		self.ivars().moving.take();
		self.ivars().events.close();
	}
}
