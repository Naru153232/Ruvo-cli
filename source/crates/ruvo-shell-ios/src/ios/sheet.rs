//! `BottomSheet` を、UIKit の標準のシートで見せる。
//!
//! SDK は面を画面の下に並べ、その左上に `sheet` という印の部品を置く。開く前の画面の写しを
//! 残してから、描画面をシートの中へ移し、面の左上がシートの左上に来るようにずらす。指、入力、
//! 重ねた部品は描画面と一緒に動くので、Engine は通常と同じに扱える。
//! シートを閉じたら、描画面を元の場所へ戻す。

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{ClassType, DefinedClass, MainThreadOnly, Message, class, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSObjectProtocol, NSSet, NSString};
use objc2_ui_kit::{
	UIColor, UIEdgeInsets, UIEvent, UIGestureRecognizer, UIPanGestureRecognizer, UITouch, UIView,
	UIViewAutoresizing, UIViewController,
};
use ruvo_platform::{
	Control, ControlEvent, ControlKind, NodeId, Overlay, OverlayContent, Point, PointerPhase,
};

use super::controller::RootController;
use super::platform::OverlayList;

/// 止まる高さの名前の前置き。後ろに `detents` の番号を付ける。
const DETENT: &str = "ruvo-";

/// 開いているシート。
pub struct Sheet {
	node: NodeId,
	screen: Retained<SheetScreen>,
	/// 開く前の画面の写し。描画面がシートにある間、後ろに見せる。
	snapshot: Retained<UIView>,
	/// 描画面を移す前の安全な範囲。シートの中の値で配置し直さないようにする。
	insets: UIEdgeInsets,
	/// SDK から最後に届いた指定と、面の上端の位置。
	control: Control,
	top: f64,
	/// 今の止まる高さの番号。
	index: usize,
	/// 閉じ始めたか、閉じ終えたか。
	dismissed: bool,
}

/// [`SheetScreen`] が持つ状態。
pub struct ScreenIvars {
	owner: Weak<RootController>,
}

define_class!(
	/// シートの中身。描画面に触れた指は、応答の順にここへ届くので、画面の管理に渡す。
	// SAFETY: 上書きするメソッドは UIViewController の約束を守る。Drop はない。
	#[unsafe(super(UIViewController))]
	#[thread_kind = MainThreadOnly]
	#[ivars = ScreenIvars]
	pub struct SheetScreen;

	impl SheetScreen {
		/// 指が触れた。
		#[unsafe(method(touchesBegan:withEvent:))]
		fn touches_began(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.forward(touches, event, PointerPhase::Down);
		}

		/// 指が動いた。
		#[unsafe(method(touchesMoved:withEvent:))]
		fn touches_moved(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.forward(touches, event, PointerPhase::Move);
		}

		/// 指を離した。
		#[unsafe(method(touchesEnded:withEvent:))]
		fn touches_ended(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.forward(touches, event, PointerPhase::Up);
		}

		/// OS が指を取り上げた。シートを動かし始めたときも届く。
		#[unsafe(method(touchesCancelled:withEvent:))]
		fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
			self.forward(touches, event, PointerPhase::Cancel);
		}

		/// 回転などでシートの大きさが変わった。
		#[unsafe(method(viewDidLayoutSubviews))]
		fn did_layout(&self) {
			// SAFETY: 引数も戻り値もない、親クラスのメソッドを呼ぶ。
			let _: () = unsafe { msg_send![super(self), viewDidLayoutSubviews] };

			if let Some(owner) = self.ivars().owner.load() {
				owner.place_sheet();
			}
		}

		/// 利用者が引くか、背景を押して閉じ終えた。
		#[unsafe(method(presentationControllerDidDismiss:))]
		fn did_dismiss(&self, _presentation: &AnyObject) {
			if let Some(owner) = self.ivars().owner.load() {
				owner.sheet_dismissed();
			}
		}

		/// 利用者が止まる高さを変えた。
		#[unsafe(method(sheetPresentationControllerDidChangeSelectedDetentIdentifier:))]
		fn detent_changed(&self, presentation: &AnyObject) {
			// SAFETY: UISheetPresentationController の公開されたプロパティで、文字列か nil を返す。
			let name: Option<Retained<NSString>> =
				unsafe { msg_send![presentation, selectedDetentIdentifier] };
			let index = name.and_then(|name| name.to_string().strip_prefix(DETENT)?.parse().ok());

			if let (Some(owner), Some(index)) = (self.ivars().owner.load(), index) {
				owner.detent_selected(index);
			}
		}
	}

	unsafe impl NSObjectProtocol for SheetScreen {}
);

impl SheetScreen {
	/// 指を画面の管理に渡す。
	fn forward(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>, phase: PointerPhase) {
		if let Some(owner) = self.ivars().owner.load() {
			owner.touches(touches, event, phase);
		}
	}

	/// 中身のビュー。
	fn content(&self) -> Retained<UIView> {
		// SAFETY: view は読むと作られ、nil にならない。
		unsafe { msg_send![self, view] }
	}

	/// シートの設定を持つ相手。
	fn presentation(&self) -> Option<Retained<AnyObject>> {
		// SAFETY: 公開されたプロパティで、pageSheet では値を返す。
		unsafe { msg_send![self, sheetPresentationController] }
	}
}

/// 一覧からシートの印を取り出す。印は UIKit の部品にしない。
pub fn take(list: &mut OverlayList) -> Option<Overlay> {
	let found = list.iter().position(|(overlay, _)| {
		matches!(&overlay.content, OverlayContent::Control(control) if control.kind == ControlKind::Sheet)
	})?;

	Some(list.remove(found).0)
}

/// 止まる高さを読む。中身の高さが分かる前の 0 があるときは空にする。
fn heights(control: &Control) -> Vec<f64> {
	let list: Vec<f64> = (control.items.iter())
		.filter_map(|item| item.parse().ok())
		.filter(|height| *height > 0.0)
		.collect();

	if list.len() == control.items.len() {
		list
	} else {
		Vec::new()
	}
}

/// 止まる高さ、つまみ、閉じられるかをシートに反映する。高さは低い順に並べる。
fn configure(screen: &SheetScreen, control: &Control, index: usize) {
	// SAFETY: 公開されたプロパティに、真偽値を渡す。
	let _: () = unsafe { msg_send![screen, setModalInPresentation: control.min == "fixed"] };

	let Some(sheet) = screen.presentation() else {
		return;
	};
	let mut list: Vec<(usize, f64)> = heights(control).into_iter().enumerate().collect();

	list.sort_by(|a, b| a.1.total_cmp(&b.1));

	let detents: Vec<Retained<AnyObject>> = list
		.into_iter()
		.map(|(number, height)| {
			let resolve = RcBlock::new(move |_: *mut AnyObject| -> f64 { height });
			let name = NSString::from_str(&format!("{DETENT}{number}"));

			// SAFETY: iOS 16 以降だけで呼ぶ。名前と、高さを返すブロックを受け取る。
			let made: Retained<AnyObject> = unsafe {
				msg_send![
					class!(UISheetPresentationControllerDetent),
					customDetentWithIdentifier: &*name,
					resolver: &*resolve,
				]
			};

			made
		})
		.collect();
	let selected = NSString::from_str(&format!("{DETENT}{index}"));

	// SAFETY: どれも UISheetPresentationController の公開されたプロパティで、型は宣言に合わせている。
	unsafe {
		let _: () = msg_send![&*sheet, setDetents: &*NSArray::from_retained_slice(&detents)];
		let _: () = msg_send![&*sheet, setSelectedDetentIdentifier: &*selected];
		let _: () = msg_send![&*sheet, setPrefersGrabberVisible: control.at_max];
		let _: () = msg_send![&*sheet, setDelegate: screen];
	}
}

impl RootController {
	/// 新しい一覧の印に合わせて、シートを開く、直す、閉じる。
	pub(super) fn sync_sheet(&self, found: Option<Overlay>) {
		let found = found.and_then(|overlay| match overlay.content {
			OverlayContent::Control(control) => {
				Some((overlay.node, control, f64::from(overlay.frame.y)))
			}
			_ => None,
		});
		let current = self.ivars().sheet.borrow().as_ref().map(|sheet| {
			(
				sheet.node,
				sheet.dismissed,
				sheet.control.text.clone(),
				sheet.screen.presentingViewController().is_some(),
			)
		});

		match (current, found) {
			(None, Some((node, control, top))) => self.open_sheet(node, control, top),
			// 印がなくなった。動きの途中なら打ち切って、描画面を戻す。
			(Some((_, dismissed, ..)), None) => {
				if !dismissed {
					self.dismiss_sheet(false);
				}

				self.end_sheet();
			}
			(Some((old, dismissed, round, leaving)), Some((node, control, top))) => {
				let closing = control.text == "closing";

				if old != node {
					self.dismiss_sheet(false);
					self.end_sheet();
					self.open_sheet(node, control, top);
				} else if dismissed && !closing && control.text != round {
					// アプリが開いたままにしたので開き直す。閉じる動きの途中なら、終わりを待つ。
					if leaving {
						self.update_dismissed(control, top);
					} else {
						self.end_sheet();
						self.open_sheet(node, control, top);
					}
				} else if !dismissed && closing {
					self.dismiss_sheet(true);
				} else if !dismissed {
					self.update_sheet(control, top);
				}
			}
			(None, None) => {}
		}
	}

	/// 閉じる動きの途中で届いた指定を覚える。
	fn update_dismissed(&self, control: Control, top: f64) {
		if let Some(sheet) = self.ivars().sheet.borrow_mut().as_mut() {
			sheet.control = control;
			sheet.top = top;
		}
	}

	/// 閉じる動きが終わった。途中で開き直しを求められていれば、もう一度出す。
	fn sheet_closed(&self) {
		let again = (self.ivars().sheet.borrow().as_ref())
			.filter(|sheet| sheet.dismissed && sheet.control.text != "closing")
			.map(|sheet| (sheet.node, sheet.control.clone(), sheet.top));

		self.restore_canvas();

		if let Some((node, control, top)) = again {
			self.end_sheet();
			self.open_sheet(node, control, top);
		}
	}

	/// 画面の写しを残して描画面をシートへ移し、シートを出す。
	fn open_sheet(&self, node: NodeId, control: Control, top: f64) {
		let list = heights(&control);

		if control.text == "closing" || list.is_empty() {
			return;
		}

		let canvas = self.text_view();
		let Some(container) = canvas.superview() else {
			return;
		};
		let Some(snapshot) = canvas.snapshotViewAfterScreenUpdates(false) else {
			return;
		};
		let index = (control.value.unwrap_or(0.0).max(0.0) as usize).min(list.len() - 1);
		let screen = SheetScreen::alloc(self.mtm()).set_ivars(ScreenIvars {
			owner: Weak::from_retained(&self.retain()),
		});
		// SAFETY: UIViewController の init を呼ぶ。
		let screen: Retained<SheetScreen> = unsafe { msg_send![super(screen), init] };
		let insets = canvas.safeAreaInsets();
		let content = screen.content();

		content.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
		snapshot.setFrame(canvas.frame());
		snapshot.setUserInteractionEnabled(false);
		container.addSubview(&snapshot);
		configure(&screen, &control, index);
		*self.ivars().sheet.borrow_mut() = Some(Sheet {
			node,
			screen: screen.clone(),
			snapshot,
			insets,
			control,
			top,
			index,
			dismissed: false,
		});
		canvas.setAutoresizingMask(UIViewAutoresizing::None);
		content.addSubview(canvas);
		self.place_sheet();
		canvas.refresh_accessibility();
		self.top_screen()
			.presentViewController_animated_completion(&screen, true, None);
	}

	/// 届いた指定に合わせて、開いているシートを直す。
	fn update_sheet(&self, control: Control, top: f64) {
		let changed = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};
			let old = &sheet.control;
			let changed = (&old.items, &old.min, old.at_max, old.value)
				!= (&control.items, &control.min, control.at_max, control.value);

			if old.value != control.value {
				sheet.index = control.value.unwrap_or(0.0).max(0.0) as usize;
			}

			sheet.control = control.clone();
			sheet.top = top;
			changed.then(|| (sheet.screen.clone(), sheet.index))
		};

		if let Some((screen, index)) = changed
			&& !heights(&control).is_empty()
		{
			configure(&screen, &control, index);
		}

		self.place_sheet();
	}

	/// 面の左上がシートの左上に来るように、描画面を置く。
	pub(super) fn place_sheet(&self) {
		let Some((screen, top)) = (self.ivars().sheet.try_borrow().ok()).and_then(|slot| {
			(slot.as_ref().filter(|sheet| !sheet.dismissed))
				.map(|sheet| (sheet.screen.clone(), sheet.top))
		}) else {
			return;
		};
		let canvas = self.text_view();
		let content = screen.content();

		if (canvas.superview()).is_none_or(|parent| !std::ptr::eq(&*parent, &*content)) {
			return;
		}

		// 回転の後は、ウィンドウの大きさに合わせ直す。
		let size = (content.window()).map_or(canvas.bounds().size, |window| window.bounds().size);
		let x = (content.bounds().size.width - size.width) / 2.0;

		canvas.setFrame(CGRect::new(
			CGPoint::new(x, -top),
			CGSize::new(size.width, size.height),
		));
		self.update_viewport();
	}

	/// 描画面を元の場所へ戻す。写しは、SDK が面を片付けるまで手前に残す。
	fn restore_canvas(&self) {
		let Some(snapshot) =
			(self.ivars().sheet.borrow().as_ref()).map(|sheet| sheet.snapshot.clone())
		else {
			return;
		};
		let canvas = self.text_view();
		let Some(container) = snapshot.superview() else {
			return;
		};

		canvas.setFrame(container.bounds());
		canvas.setAutoresizingMask(
			UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
		);
		container.insertSubview_belowSubview(canvas, &snapshot);
		canvas.refresh_accessibility();
		self.becomeFirstResponder();
	}

	/// アプリの指定でシートを閉じる。閉じる動きの後に描画面を戻す。
	fn dismiss_sheet(&self, animated: bool) {
		let screen = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};

			sheet.dismissed = true;
			sheet.control.text = "closing".to_owned();
			sheet.screen.clone()
		};

		if !animated {
			screen.dismissViewControllerAnimated_completion(false, None);
			self.restore_canvas();
			return;
		}

		let owner = Weak::from_retained(&self.retain());
		let done = RcBlock::new(move || {
			if let Some(owner) = owner.load() {
				owner.sheet_closed();
			}
		});

		screen.dismissViewControllerAnimated_completion(true, Some(&done));
	}

	/// 写しを外して、シートの状態を捨てる。描画面がシートに残っていれば先に戻す。
	fn end_sheet(&self) {
		self.restore_canvas();

		if let Some(sheet) = self.ivars().sheet.take() {
			sheet.snapshot.removeFromSuperview();
		}

		self.update_viewport();
	}

	/// 利用者が閉じた。描画面を戻してから、アプリに知らせる。
	fn sheet_dismissed(&self) {
		let node = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};

			sheet.dismissed = true;
			sheet.node
		};

		self.restore_canvas();
		self.drive(|host| host.engine.control_event(node, ControlEvent::Change(1.0)));
	}

	/// 利用者が選んだ高さをアプリに知らせる。値は番号に 2 を足して、閉じる通知と分ける。
	fn detent_selected(&self, index: usize) {
		let node = {
			let mut slot = self.ivars().sheet.borrow_mut();
			let Some(sheet) = slot.as_mut() else {
				return;
			};

			sheet.index = index;
			sheet.node
		};

		self.drive(|host| {
			host.engine
				.control_event(node, ControlEvent::Change(index as f32 + 2.0));
		});
	}

	/// シートが開いている間の、移す前の安全な範囲。
	pub(super) fn sheet_insets(&self) -> Option<UIEdgeInsets> {
		(self.ivars().sheet.try_borrow().ok())?
			.as_ref()
			.map(|sheet| sheet.insets)
	}

	/// シートを引く操作を始めてよいか。シートを開いていなければ `None`。
	///
	/// いちばん高い位置の上向き、中身をスクロールした後の下向き、横向きは、中身の操作にする。
	pub(super) fn sheet_allows(&self, recognizer: &UIGestureRecognizer) -> Option<bool> {
		let slot = self.ivars().sheet.try_borrow().ok()?;
		let sheet = slot.as_ref().filter(|sheet| !sheet.dismissed)?;

		if !recognizer.isKindOfClass(UIPanGestureRecognizer::class()) {
			return None;
		}

		let canvas = self.text_view();

		if (recognizer.view()).is_some_and(|view| std::ptr::eq(&*view, &***canvas)) {
			return None;
		}

		// SAFETY: 上で UIPanGestureRecognizer だと確かめた。ビューの座標の速さを返す。
		let velocity: CGPoint = unsafe { msg_send![recognizer, velocityInView: &**canvas] };
		// SAFETY: 同じ認識器の、描画面の座標の位置を返す。
		let at: CGPoint = unsafe { msg_send![recognizer, locationInView: &**canvas] };
		let at = Point {
			x: at.x as f32,
			y: at.y as f32,
		};
		// スクロールの移動量は、指の動きと逆の向き。
		let travel = Point {
			x: -velocity.x as f32,
			y: -velocity.y as f32,
		};
		// 回す一覧などの上の指は、シートではなく中身の操作にする。
		let held = (self.ivars().host.try_borrow().ok()).is_some_and(|host| {
			(host.as_ref()).is_some_and(|host| host.engine.holds_scroll_at(at, travel))
		});

		if held {
			return Some(false);
		}

		let list = heights(&sheet.control);
		let tallest = list.iter().copied().fold(0.0, f64::max);
		let at_top = list
			.get(sheet.index)
			.is_none_or(|height| *height >= tallest);

		Some(if velocity.y.abs() <= velocity.x.abs() {
			false
		} else if velocity.y < 0.0 {
			!at_top
		} else {
			// at_min は、中身が先頭から離れている印。
			!sheet.control.at_min
		})
	}
}
