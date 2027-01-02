//! 下からのシート、全画面、中央の確認画面、左右の引き出しを UIKit の画面で見せる。
//!
//! SDK はシート・全画面・確認画面・引き出しの面に `sheet` という印を付ける。開く前の
//! 画面の写しを残してから、描画面を UIKit の画面へ移す。指、入力、重ねた部品は描画面と一緒に
//! 動くので、Engine は通常と同じに扱える。
//! シートを閉じたら、描画面を元の場所へ戻す。

mod cover;
mod lifecycle;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{ClassType, DefinedClass, MainThreadOnly, class, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSObjectProtocol, NSSet, NSString};
use objc2_ui_kit::{
	UIEdgeInsets, UIEvent, UIGestureRecognizer, UIPanGestureRecognizer, UITouch, UIView,
	UIViewController,
};
use ruvo_platform::{Control, ControlEvent, NodeId, Point, PointerPhase, Rect};

pub(super) use ruvo_shell_ios::presentation::take_all;
use ruvo_shell_ios::presentation::{Kind, heights, sheet_motion};

use super::controller::RootController;
use cover::Cover;

/// 止まる高さの名前の前置き。後ろに `detents` の番号を付ける。
const DETENT: &str = "ruvo-";

/// 閉じる動きの途中と、既に UIKit から外れた状態を分ける。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
	Open,
	Leaving,
	Closed,
}

/// 開いているシート。
pub struct Sheet {
	node: NodeId,
	screen: Retained<SheetScreen>,
	/// 開く前の画面の写し。描画面がシートにある間、後ろに見せる。
	snapshot: Retained<UIView>,
	/// 描画面を移す前の安全な範囲。シートの中の値で配置し直さないようにする。
	insets: UIEdgeInsets,
	/// SDK から最後に届いた指定と、面の位置。
	control: Control,
	frame: Rect,
	/// 今の止まる高さの番号。
	index: usize,
	phase: Phase,
	/// UIKit に表示を断られ、出し直しを待っている。
	refused: bool,
	/// メニューと重なって UIKit が退場を始めず、やり直しを待っている。
	stuck: bool,
	/// 何回目の退場か。前の回の遅い完了で、今の退場を終わらせない。
	round: u32,
	/// 今の退場を起こした操作の番号。やり直しと完了の記録に使い、退場が終われば空にする。
	operations: Vec<u32>,
}

/// [`SheetScreen`] が持つ状態。
pub struct ScreenIvars {
	owner: Weak<RootController>,
	kind: Kind,
	cover: Option<Cover>,
}

ruvo_host_apple::guarded_class!(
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

		/// 確認画面か引き出しの外側を押した。アプリが表示を変えるまで閉じない。
		#[unsafe(method(ruvoBackdrop))]
		fn backdrop(&self) {
			if let Some(owner) = self.ivars().owner.load() {
				owner.request_close(self);
			}
		}

		/// 利用者が引くか、背景を押して閉じ終えた。
		#[unsafe(method(presentationControllerDidDismiss:))]
		fn did_dismiss(&self, _presentation: &AnyObject) {
			if let Some(owner) = self.ivars().owner.load() {
				owner.sheet_dismissed(self);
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
				owner.detent_selected(self, index);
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
	/// 背景を押したときは、現在の表示で閉じる操作を受け付けている場合にだけ知らせる。
	fn request_close(&self, sender: &SheetScreen) {
		let node = {
			let slot = self.ivars().sheets.borrow();
			let Some(sheet) = slot.last() else {
				return;
			};

			if sheet.phase != Phase::Open
				|| sheet.control.min == "fixed"
				|| !std::ptr::eq(&*sheet.screen, sender)
			{
				return;
			}

			sheet.node
		};

		self.drive(move |host| {
			host.engine.control_event(node, ControlEvent::Change(1.0));
		});
	}

	/// 利用者が閉じた。描画面を戻してから、アプリに知らせる。
	fn sheet_dismissed(&self, sender: &SheetScreen) {
		let node = {
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot
				.last_mut()
				.filter(|sheet| sheet.phase == Phase::Open && std::ptr::eq(&*sheet.screen, sender))
			else {
				return;
			};

			sheet.phase = Phase::Closed;
			sheet.node
		};

		self.restore_canvas();
		self.drive(move |host| {
			host.engine.control_event(node, ControlEvent::Change(1.0));
		});
	}

	/// 利用者が選んだ高さをアプリに知らせる。値は番号に 2 を足して、閉じる通知と分ける。
	fn detent_selected(&self, sender: &SheetScreen, index: usize) {
		let node = {
			let mut slot = self.ivars().sheets.borrow_mut();
			let Some(sheet) = slot
				.last_mut()
				.filter(|sheet| sheet.phase == Phase::Open && std::ptr::eq(&*sheet.screen, sender))
			else {
				return;
			};

			sheet.index = index;
			sheet.node
		};

		self.drive(move |host| {
			host.engine
				.control_event(node, ControlEvent::Change(index as f32 + 2.0));
		});
	}

	/// シートが開いている間の、移す前の安全な範囲。
	pub(super) fn sheet_insets(&self) -> Option<UIEdgeInsets> {
		(self.ivars().sheets.try_borrow().ok())?
			.first()
			.map(|sheet| sheet.insets)
	}

	/// シートを引く操作を始めてよいか。シートを開いていなければ `None`。
	///
	/// いちばん高い位置の上向き、中身をスクロールした後の下向き、横向きは、中身の操作にする。
	pub(super) fn sheet_allows(&self, recognizer: &UIGestureRecognizer) -> Option<bool> {
		let slot = self.ivars().sheets.try_borrow().ok()?;
		let sheet = slot.last().filter(|sheet| sheet.phase == Phase::Open)?;

		if sheet.screen.ivars().kind != Kind::Sheet
			|| !recognizer.isKindOfClass(UIPanGestureRecognizer::class())
		{
			return None;
		}

		let canvas = self.text_view();

		if (recognizer.view()).is_some_and(|view| std::ptr::eq(&*view, &***canvas)) {
			return None;
		}

		// SAFETY: 上で UIPanGestureRecognizer だと確かめた。ビューの座標の速さを返す。
		let velocity: CGPoint = unsafe { msg_send![recognizer, velocityInView: &**canvas] };
		// SAFETY: 同じ認識器の、描画面の座標の移動量を返す。
		let moved: CGPoint = unsafe { msg_send![recognizer, translationInView: &**canvas] };
		// SAFETY: 同じ認識器の、描画面の座標の位置を返す。
		let at: CGPoint = unsafe { msg_send![recognizer, locationInView: &**canvas] };
		let at = Point {
			x: at.x as f32,
			y: at.y as f32,
		};
		let motion = sheet_motion((velocity.x, velocity.y), (moved.x, moved.y));

		// 下へ引く指は、触れ始めた位置の中身を調べる。固定した見出しに、本文のスクロールを当てはめない。
		let start = Point {
			x: at.x - moved.x as f32,
			y: at.y - moved.y as f32,
		};
		let scrolled = self
			.ivars()
			.events
			.with_host(self, |host| host.engine.scrolled_at(start))
			.unwrap_or(sheet.control.at_min);
		#[cfg(feature = "development")]
		eprintln!(
			"[sheet] at ({}, {}), velocity ({}, {}), moved ({}, {}), scrolled {}",
			at.x, at.y, velocity.x, velocity.y, moved.x, moved.y, scrolled
		);

		// 向きが分からないうちは断らない。断ると、その指ではシートを引けなくなる。
		let (x, y) = motion?;
		// スクロールの移動量は、指の動きと逆の向き。
		let travel = Point {
			x: -x as f32,
			y: -y as f32,
		};
		// 回す一覧などの上の指は、シートではなく中身の操作にする。
		let held = self
			.ivars()
			.events
			.with_host(self, |host| host.engine.holds_scroll_at(at, travel))
			.unwrap_or(false);

		if held {
			return Some(false);
		}

		let list = heights(&sheet.control);
		let tallest = list.iter().copied().fold(0.0, f64::max);
		let at_top = list
			.get(sheet.index)
			.is_none_or(|height| *height >= tallest);

		Some(if y.abs() <= x.abs() {
			false
		} else if y < 0.0 {
			!at_top
		} else {
			// 指の下の中身が先頭から離れていれば、中身を戻す操作にする。
			!scrolled
		})
	}
}
