//! 警告、操作の一覧、メニュー、日付と時刻と色の選択を、AppKit の表示で出す。
//!
//! macOS に画面の下から出る一覧はないので、操作の一覧も警告として出す。
//! メニューは閉じるまで戻らないので、依頼の反映が終わった次の番に開く。

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message, sel};
use objc2_app_kit::{
	NSAlert, NSAlertFirstButtonReturn, NSColorPanel, NSColorWell, NSControlStateValueOn,
	NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle, NSMenu, NSMenuItem, NSModalResponse,
	NSSecureTextField, NSTextField,
};
use objc2_foundation::{
	NSDate, NSObjectNSDelayedPerforming, NSPoint, NSRect, NSSize, NSString, NSTimeZone,
};
use ruvo_platform::{
	DialogAnswer, DialogButton, DialogKind, DialogRequest, DialogRole, DialogSupport,
};

use super::control::{color_text, color_well, ns_color, parse_color};
use super::view::HostView;

/// 開いている表示。
enum Shown {
	Alert(Retained<NSAlert>),
	Menu(Retained<NSMenu>),
}

/// 開いている表示と、結果に付ける番号。
pub struct Open {
	id: u32,
	shown: Shown,
}

/// 使える種類。
pub const SUPPORT: DialogSupport = DialogSupport {
	alert: true,
	sheet: true,
	menu: true,
	date: true,
	time: true,
	month: false,
	popover: false,
	steps: false,
	color: true,
};

/// 警告のボタンを足す順。AppKit は最初のボタンを標準にして右端か一番上に置く。
fn order(buttons: &[DialogButton], kind: DialogKind) -> Vec<usize> {
	let is_cancel = |index: &usize| buttons[*index].role == DialogRole::Cancel;
	let mut order: Vec<usize> = (0..buttons.len())
		.filter(|index| !is_cancel(index))
		.collect();

	// 確認の画面は最後のボタンが進む操作、一覧は書いた順に並べる。
	if kind != DialogKind::Sheet {
		order.reverse();
	}

	order.extend((0..buttons.len()).filter(is_cancel));
	order
}

impl HostView {
	/// 依頼を預かり、次の番に開く。
	pub(super) fn queue_dialog(&self, request: DialogRequest) {
		self.ivars().waiting_dialogs.borrow_mut().push(request);
		// SAFETY: 引数のない、このクラスのメソッドを、メインスレッドの次の番に呼ぶ。
		unsafe {
			self.performSelector_withObject_afterDelay(sel!(ruvoOpenDialogs), None, 0.0);
		}
	}

	/// 預かった依頼を開く。
	pub(super) fn open_dialogs(&self) {
		let waiting = std::mem::take(&mut *self.ivars().waiting_dialogs.borrow_mut());

		for request in waiting {
			// 開く途中で失敗したら、選ばずに閉じたものとして答え、残りの依頼を続ける。
			ruvo_host_apple::callback_or(
				|| match request.kind {
					DialogKind::Menu => self.open_menu(&request),
					_ => self.open_alert(&request),
				},
				|| self.answer_dialog(request.id, DialogAnswer::default()),
			);
		}
	}

	/// ウィンドウに付けた警告を開く。
	fn open_alert(&self, request: &DialogRequest) {
		let mtm = self.mtm();
		let id = request.id;
		let Some(window) = self.window() else {
			return self.answer_dialog(id, DialogAnswer::default());
		};
		let alert = NSAlert::new(mtm);
		let order = order(&request.buttons, request.kind);

		alert.setMessageText(&NSString::from_str(&request.title));
		alert.setInformativeText(&NSString::from_str(&request.message));

		for index in &order {
			let given = &request.buttons[*index];
			let button = alert.addButtonWithTitle(&NSString::from_str(&given.label));

			button.setEnabled(!given.disabled);

			match given.role {
				DialogRole::Cancel => button.setKeyEquivalent(&NSString::from_str("\u{1b}")),
				DialogRole::Destructive => {
					button.setHasDestructiveAction(true);
					// 元に戻せない操作を、Return だけでは進めない。
					button.setKeyEquivalent(&NSString::new());
				}
				DialogRole::Normal => {}
			}
		}

		let kind = request.kind;
		let well = (kind == DialogKind::Color).then(|| {
			let well = self.color_picker(request);

			alert.setAccessoryView(Some(&well));
			well
		});
		let input = request.input.as_ref().filter(|_| kind != DialogKind::Color);
		let field = input.map(|input| {
			let field: Retained<NSTextField> = if input.secure {
				NSSecureTextField::new(mtm).into_super()
			} else {
				NSTextField::new(mtm)
			};

			field.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(240.0, 24.0)));
			field.setStringValue(&NSString::from_str(&input.value));
			field.setPlaceholderString(Some(&NSString::from_str(&input.placeholder)));
			alert.setAccessoryView(Some(&field));
			alert.window().setInitialFirstResponder(Some(&field));
			field
		});
		let picker = matches!(kind, DialogKind::Date | DialogKind::Time).then(|| {
			let picker = self.date_picker(request);

			alert.setAccessoryView(Some(&picker));
			alert.window().setInitialFirstResponder(Some(&picker));
			picker
		});
		let view = Weak::from_retained(&self.retain());
		let done = RcBlock::new(move |response: NSModalResponse| {
			ruvo_host_apple::callback(|| {
				let place = usize::try_from(response - NSAlertFirstButtonReturn).ok();
				let button = place.and_then(|place| order.get(place).copied());
				let text = if let Some(field) = &field {
					Some(field.stringValue().to_string())
				} else if let Some(picker) = &picker {
					let seconds = picker.dateValue().timeIntervalSince1970() as i64;

					Some(DialogRequest::moment_text(kind, seconds))
				} else if let Some(well) = &well {
					// 色のパネルも一緒に閉じる。
					well.deactivate();
					NSColorPanel::sharedColorPanel(well.mtm()).orderOut(None);
					color_text(&well.color())
				} else {
					None
				};

				if let Some(view) = view.load() {
					view.answer_dialog(
						id,
						DialogAnswer {
							button,
							text: text.unwrap_or_default(),
						},
					);
				}
			});
		});

		self.ivars().dialog.replace(Some(Open {
			id,
			shown: Shown::Alert(alert.clone()),
		}));
		alert.beginSheetModalForWindow_completionHandler(&window, Some(&done));
	}

	/// 押すと色のパネルが開く部品を作り、最初の色を入れる。
	fn color_picker(&self, request: &DialogRequest) -> Retained<NSColorWell> {
		let mtm = self.mtm();
		let well = color_well(mtm);
		let first = request.input.as_ref().map_or("", |input| &input.value);

		NSColorPanel::sharedColorPanel(mtm).setShowsAlpha(true);
		well.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(120.0, 32.0)));

		if let Some(color) = ns_color(parse_color(first)) {
			well.setColor(&color);
		}

		well
	}

	/// 日付は暦、時刻は数字の欄で選ぶ部品を作る。端末の時差でずれないよう、協定世界時で表す。
	fn date_picker(&self, request: &DialogRequest) -> Retained<NSDatePicker> {
		let picker = NSDatePicker::new(self.mtm());
		let date = |seconds: i64| NSDate::dateWithTimeIntervalSince1970(seconds as f64);
		let is_date = request.kind == DialogKind::Date;

		picker.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
		picker.setDatePickerStyle(if is_date {
			NSDatePickerStyle::ClockAndCalendar
		} else {
			NSDatePickerStyle::TextFieldAndStepper
		});
		picker.setDatePickerElements(if is_date {
			NSDatePickerElementFlags::YearMonthDay
		} else {
			NSDatePickerElementFlags::HourMinute
		});
		picker.setMinDate(request.moment.min.map(date).as_deref());
		picker.setMaxDate(request.moment.max.map(date).as_deref());
		picker.setDateValue(&date(request.moment.value));
		picker.sizeToFit();
		picker
	}

	/// 指定した位置からメニューを開き、閉じるまで待つ。
	fn open_menu(&self, request: &DialogRequest) {
		let mtm = self.mtm();
		let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&request.title));
		let [x, y] = request.at.unwrap_or_default();

		// 使えるかどうかはアプリが決める。
		menu.setAutoenablesItems(false);

		if !request.title.is_empty() {
			let title = NSMenuItem::new(mtm);

			title.setTitle(&NSString::from_str(&request.title));
			title.setEnabled(false);
			menu.addItem(&title);
		}

		for (index, button) in request.buttons.iter().enumerate() {
			// SAFETY: ruvoDialogChosen: は項目を1つ受け取る、このクラスのメソッドである。
			let item = unsafe {
				NSMenuItem::initWithTitle_action_keyEquivalent(
					NSMenuItem::alloc(mtm),
					&NSString::from_str(&button.label),
					Some(sel!(ruvoDialogChosen:)),
					&NSString::new(),
				)
			};

			// SAFETY: 項目は対象を弱く参照する。メニューが閉じるまで、このビューは生きている。
			unsafe { item.setTarget(Some(self)) };
			item.setTag(index as isize);
			item.setEnabled(!button.disabled);

			if button.checked {
				item.setState(NSControlStateValueOn);
			}

			menu.addItem(&item);
		}

		// 押したまま開くと、離したことはメニューが受け取り、このビューには届かない。
		self.cancel_press();
		self.ivars().chosen.set(None);
		self.ivars().dialog.replace(Some(Open {
			id: request.id,
			shown: Shown::Menu(menu.clone()),
		}));
		menu.popUpMenuPositioningItem_atLocation_inView(
			None,
			NSPoint::new(f64::from(x), f64::from(y)),
			Some(self),
		);
		self.answer_dialog(
			request.id,
			DialogAnswer {
				button: self.ivars().chosen.take(),
				text: String::new(),
			},
		);
	}

	/// 開いた表示を、アプリに答えずに閉じる。まだ開いていない依頼は取り消す。
	pub(super) fn close_dialog(&self, id: u32) {
		self.ivars()
			.waiting_dialogs
			.borrow_mut()
			.retain(|request| request.id != id);

		let open = self
			.ivars()
			.dialog
			.borrow_mut()
			.take_if(|open| open.id == id);

		match open.map(|open| open.shown) {
			Some(Shown::Alert(alert)) => {
				if let Some(window) = self.window() {
					window.endSheet(&alert.window());
				}
			}
			Some(Shown::Menu(menu)) => menu.cancelTracking(),
			None => {}
		}
	}

	/// 答えを一度だけアプリに伝える。
	fn answer_dialog(&self, id: u32, answer: DialogAnswer) {
		let open = self
			.ivars()
			.dialog
			.borrow_mut()
			.take_if(|open| open.id == id);

		// 表示を手放すと AppKit が呼び返すことがあるので、借用を終えてから捨てる。
		drop(open);
		self.drive(move |host| host.engine.answer_dialog(id, answer));
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 役割だけを決めたボタンを作る。
	fn button(role: DialogRole) -> DialogButton {
		DialogButton {
			label: String::new(),
			role,
			disabled: false,
			checked: false,
			icon: String::new(),
			separator_before: false,
		}
	}

	/// やめるボタンは最後に、確認の進むボタンは最初に置く。
	#[test]
	fn orders_buttons() {
		let buttons = [
			button(DialogRole::Cancel),
			button(DialogRole::Normal),
			button(DialogRole::Destructive),
		];

		assert_eq!(order(&buttons, DialogKind::Alert), [2, 1, 0]);
		assert_eq!(order(&buttons, DialogKind::Sheet), [1, 2, 0]);
	}
}
