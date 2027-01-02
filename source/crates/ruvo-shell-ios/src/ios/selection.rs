//! 表示した文字と入力欄の文字の選択に、つまみと編集のメニューを出す。
//!
//! 主な機能
//! - Engine が知らせた両端へのつまみの配置
//! - 指の動きが止まった後のメニューの表示
//!
//! 選択の範囲は Engine が持つ。ここでは位置を写し、つまみの動きを伝える。

use std::cell::{Cell, OnceCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
#[allow(deprecated)]
use objc2_ui_kit::UIMenuController;
use ruvo_engine::{EditCommand, SelectionEnd};
use ruvo_platform::{Point, TextSelection};

use super::controller::RootController;
use super::handle::Handle;

/// 選択が動かなくなってからメニューを出すまでの秒数。
const MENU_DELAY: f64 = 0.3;

/// つまみの丸に重ねないよう、メニューを選択範囲から離す距離。
const MENU_MARGIN: f64 = 16.0;

/// 今の選択と、その両端に置くつまみ。
#[derive(Default)]
pub struct Selection {
	/// 選んでいなければ `None`。
	pub area: Cell<Option<TextSelection>>,
	/// つまみを動かしている間は `true`。
	held: Cell<bool>,
	/// 先頭と末尾のつまみ。最初の選択で作る。
	handles: OnceCell<[Retained<Handle>; 2]>,
}

impl RootController {
	/// 選択の位置の変化を画面に反映する。スクロールの間も、動くたびに呼ばれる。
	pub fn show_selection(&self, area: Option<TextSelection>) {
		let selection = &self.ivars().selection;

		selection.area.set(area);
		self.hide_menu();

		let Some(area) = area else {
			selection.held.set(false);

			for handle in selection.handles.get().into_iter().flatten() {
				handle.setHidden(true);
			}

			return;
		};
		let [start, end] = selection.handles.get_or_init(|| {
			[
				Handle::new(self, SelectionEnd::Start),
				Handle::new(self, SelectionEnd::End),
			]
		});

		// 何も選んでいない入力欄では、メニューだけを出す。
		if area.start == area.end {
			start.setHidden(true);
			end.setHidden(true);
		} else {
			start.place(area.start);
			end.place(area.end);
		}

		self.schedule_menu();
	}

	/// つまみを押した。
	pub fn hold_handle(&self, end: SelectionEnd) {
		self.ivars().selection.held.set(true);
		self.hide_menu();
		self.drive(move |host| host.engine.hold_selection(end));
	}

	/// つまみを動かした。
	pub fn drag_handle(&self, point: CGPoint) {
		let point = Point {
			x: point.x as f32,
			y: point.y as f32,
		};

		self.drive(move |host| host.engine.extend_selection(point));
	}

	/// つまみを離した。
	pub fn release_handle(&self) {
		self.ivars().selection.held.set(false);
		self.schedule_menu();
	}

	/// 表示中の文字に編集の命令を行う。
	pub fn edit_selection(&self, command: EditCommand) {
		self.drive(move |host| {
			host.engine.edit(command);
		});
	}

	/// 選択があれば、少し待ってからメニューを出す。待つ間に動けば、待ち直す。
	pub fn schedule_menu(&self) {
		self.cancel_menu();

		if self.ivars().selection.area.get().is_none() {
			return;
		}

		// SAFETY: 引数のない、このクラスのメソッドを指定する。UIKit は呼び終えるまで self を保持する。
		let _: () = unsafe {
			msg_send![
				self,
				performSelector: sel!(ruvoShowMenu),
				withObject: None::<&AnyObject>,
				afterDelay: MENU_DELAY
			]
		};
	}

	/// 待っているメニューの表示を取り消す。
	pub fn cancel_menu(&self) {
		// SAFETY: 予約と同じ相手、メソッド、引数を指定する。予約がなければ何も起きない。
		let _: () = unsafe {
			msg_send![
				NSObject::class(),
				cancelPreviousPerformRequestsWithTarget: self,
				selector: sel!(ruvoShowMenu),
				object: None::<&AnyObject>
			]
		};
	}

	/// 予約したメニューを出す。指が触れている間は出さず、離したときの予約に任せる。
	pub fn show_menu(&self) {
		let selection = &self.ivars().selection;
		let is_touching = !self.ivars().pointers.borrow().is_empty();
		let Some(area) = selection.area.get() else {
			return;
		};

		if selection.held.get() || is_touching {
			return;
		}

		let view = self.text_view();
		let target = menu_target(area);
		let bounds = view.bounds();
		let is_visible = target.origin.x < bounds.size.width
			&& target.origin.y < bounds.size.height
			&& target.origin.x + target.size.width > 0.0
			&& target.origin.y + target.size.height > 0.0;

		if !is_visible {
			return;
		}

		// メニューの項目は、入力先が使える命令から UIKit が選ぶ。
		// 編集中の欄があれば欄に任せ、キーボードを閉じない。
		self.restore_input();

		menu(self.mtm()).showMenuFromView_rect(view, target);
	}

	/// 出ているメニューを消す。
	fn hide_menu(&self) {
		self.cancel_menu();
		menu(self.mtm()).hideMenu();
	}
}

/// アプリで共有するメニューを返す。
///
/// iOS 16 からは非推奨だが、iOS 15 でも同じ形で使えるため、こちらだけを使う。
#[allow(deprecated)]
fn menu(mtm: MainThreadMarker) -> Retained<UIMenuController> {
	UIMenuController::sharedMenuController(mtm)
}

/// メニューが避ける範囲を、両端のキャレットとつまみを囲む矩形で返す。
fn menu_target(area: TextSelection) -> CGRect {
	let (start, end) = (area.start, area.end);
	let left = f64::from(start.x.min(end.x));
	let right = f64::from((start.x + start.width).max(end.x + end.width));
	let top = f64::from(start.y.min(end.y)) - MENU_MARGIN;
	let bottom = f64::from((start.y + start.height).max(end.y + end.height)) + MENU_MARGIN;

	CGRect::new(
		CGPoint::new(left, top),
		CGSize::new(right - left, bottom - top),
	)
}
