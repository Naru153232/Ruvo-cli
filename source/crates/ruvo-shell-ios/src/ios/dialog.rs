//! 警告、操作の一覧、メニュー、日付と時刻、色の選択を、UIKit の表示で出す。
//!
//! 同時に開くのは一つだけで、順番は SDK が守る。メニューは、押せる場所を持たない小さなボタンに
//! 付けて開く。その方法のない iOS 17.4 より前では使えないと答え、Ruvo が描く。

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyClass;
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSDate, NSString, NSTimeZone};
use objc2_ui_kit::{
	UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle, UIBarButtonItem,
	UIColor, UIContextMenuConfigurationElementOrder, UIDatePicker, UIDatePickerMode,
	UIDatePickerStyle, UIModalPresentationStyle, UINavigationController, UIPopoverArrowDirection,
	UISheetPresentationControllerDetent, UITextField, UITraitEnvironment, UIUserInterfaceIdiom,
	UIViewAutoresizing, UIViewController,
};
use ruvo_platform::{DialogAnswer, DialogKind, DialogRequest, DialogRole, DialogSupport};

use super::color_dialog::ColorScreen;
use super::controller::RootController;
use super::menu::{self, MenuButton};

/// 開いている表示。
#[derive(Clone)]
enum Shown {
	Alert(Retained<UIAlertController>),
	Picker(Retained<UINavigationController>),
	Menu(Retained<MenuButton>),
	Color(ColorScreen),
}

/// 開いている表示と、結果に付ける番号。
pub struct Open {
	id: u32,
	shown: Shown,
}

/// 使える種類を返す。
pub fn supported() -> DialogSupport {
	// `performPrimaryAction` と年月の輪は、どちらも iOS 17.4 からある。
	let recent = AnyClass::get(c"UIControl")
		.is_some_and(|class| class.instance_method(sel!(performPrimaryAction)).is_some());

	DialogSupport {
		alert: true,
		sheet: true,
		menu: recent,
		month: recent,
		date: true,
		time: true,
		color: true,
		steps: true,
	}
}

/// 空でない文字列だけを渡す。
fn text(value: &str) -> Option<Retained<NSString>> {
	(!value.is_empty()).then(|| NSString::from_str(value))
}

impl RootController {
	/// 表示を開く。前の表示が残っていれば、選ばずに閉じたことにする。
	pub(super) fn open_dialog(&self, request: &DialogRequest) {
		let left = self.ivars().dialog.borrow().as_ref().map(|open| open.id);

		if let Some(id) = left {
			self.close_dialog(id);
			self.finish_dialog(id, DialogAnswer::default());
		}

		match request.kind {
			DialogKind::Alert | DialogKind::Sheet => self.open_alert(request),
			DialogKind::Menu => self.open_menu(request),
			DialogKind::Date | DialogKind::Time | DialogKind::Month => self.open_moment(request),
			DialogKind::Color => self.open_color(request),
		}
	}

	/// 警告か操作の一覧を開く。
	fn open_alert(&self, request: &DialogRequest) {
		let mtm = self.mtm();
		let id = request.id;
		let is_sheet = request.kind == DialogKind::Sheet;
		let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
			text(&request.title).as_deref(),
			text(&request.message).as_deref(),
			if is_sheet {
				UIAlertControllerStyle::ActionSheet
			} else {
				UIAlertControllerStyle::Alert
			},
			mtm,
		);

		if let Some(input) = request.input.clone()
			&& !is_sheet
		{
			let setup = RcBlock::new(move |field: NonNull<UITextField>| {
				ruvo_host_apple::callback(|| {
					// SAFETY: UIKit は呼び出しの間だけ有効な入力欄を渡す。
					let field = unsafe { field.as_ref() };

					field.setText(Some(&NSString::from_str(&input.value)));
					field.setPlaceholder(Some(&NSString::from_str(&input.placeholder)));
					// SAFETY: UITextInputTraits の公開されたプロパティで、真偽値だけを渡す。
					let _: () = unsafe { msg_send![field, setSecureTextEntry: input.secure] };
				});
			});

			alert.addTextFieldWithConfigurationHandler(Some(&setup));
		}

		for (index, button) in request.buttons.iter().enumerate() {
			let controller = Weak::from_retained(&self.retain());
			let shown = Weak::from_retained(&alert);
			let chosen = RcBlock::new(move |_: NonNull<UIAlertAction>| {
				ruvo_host_apple::callback(|| {
					let field = shown
						.load()
						.and_then(|alert| alert.textFields())
						.and_then(|fields| fields.firstObject());
					let text = field.and_then(|field| field.text());

					if let Some(controller) = controller.load() {
						controller.finish_dialog(
							id,
							DialogAnswer {
								button: Some(index),
								text: text.map(|text| text.to_string()).unwrap_or_default(),
							},
						);
					}
				});
			});
			let action = UIAlertAction::actionWithTitle_style_handler(
				Some(&NSString::from_str(&button.label)),
				match button.role {
					DialogRole::Normal => UIAlertActionStyle::Default,
					DialogRole::Cancel => UIAlertActionStyle::Cancel,
					DialogRole::Destructive => UIAlertActionStyle::Destructive,
				},
				Some(&chosen),
				mtm,
			);

			action.setEnabled(!button.disabled);
			alert.addAction(&action);
		}

		// iPad では吹き出しになり、出す場所がなければ OS がアプリを終了させる。
		// iOS 26 は iPhone でも場所を指定できるが、指定すると細い吹き出しになり、
		// やめるボタンと下からの動きがなくなるので、iPad だけで指定する。
		// SAFETY: メインスレッドで画面の特性を読むだけである。
		let is_pad =
			unsafe { self.traitCollection().userInterfaceIdiom() } == UIUserInterfaceIdiom::Pad;
		let popover = alert.popoverPresentationController().filter(|_| is_pad);

		if let Some(popover) = popover {
			let view = self.text_view();
			let size = view.bounds().size;
			let at = request.at.map_or(
				CGPoint::new(size.width / 2.0, size.height / 2.0),
				|[x, y]| CGPoint::new(f64::from(x), f64::from(y)),
			);

			popover.setSourceView(Some(view));
			popover.setSourceRect(CGRect::new(at, CGSize::new(1.0, 1.0)));

			if request.at.is_none() {
				popover.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
			}
		}

		*self.ivars().dialog.borrow_mut() = Some(Open {
			id,
			shown: Shown::Alert(alert.clone()),
		});
		self.top_screen()
			.presentViewController_animated_completion(&alert, true, None);
	}

	/// 日付は暦、時刻と年月は回す輪で選ぶ画面を、下から出す。
	fn open_moment(&self, request: &DialogRequest) {
		let mtm = self.mtm();
		let (id, kind) = (request.id, request.kind);
		let date = |seconds: i64| NSDate::dateWithTimeIntervalSince1970(seconds as f64);
		let picker = UIDatePicker::new(mtm);
		let is_date = kind == DialogKind::Date;

		picker.setDatePickerMode(match kind {
			DialogKind::Date => UIDatePickerMode::Date,
			DialogKind::Month => UIDatePickerMode::YearAndMonth,
			_ => UIDatePickerMode::Time,
		});
		picker.setPreferredDatePickerStyle(if is_date {
			UIDatePickerStyle::Inline
		} else {
			UIDatePickerStyle::Wheels
		});
		// 端末の時差で日付がずれないよう、協定世界時で表す。
		picker.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
		picker.setMinuteInterval(request.moment.step.into());
		picker.setMinimumDate(request.moment.min.map(date).as_deref());
		picker.setMaximumDate(request.moment.max.map(date).as_deref());
		picker.setDate(&date(request.moment.value));

		let content = UIViewController::new(mtm);

		if let Some(view) = content.view() {
			let size = view.bounds().size;
			let wanted = picker.sizeThatFits(size);

			view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
			// 題名の下に置き、画面の幅が変わっても中央に保つ。
			picker.setFrame(CGRect::new(
				CGPoint::new((size.width - wanted.width) / 2.0, 64.0),
				wanted,
			));
			picker.setAutoresizingMask(
				UIViewAutoresizing::FlexibleLeftMargin | UIViewAutoresizing::FlexibleRightMargin,
			);
			view.addSubview(&picker);
		}

		let screen = UINavigationController::initWithRootViewController(
			UINavigationController::alloc(mtm),
			&content,
		);
		let item = content.navigationItem();

		item.setTitle(text(&request.title).as_deref());

		for (index, button) in request.buttons.iter().enumerate() {
			let controller = Weak::from_retained(&self.retain());
			let shown = Weak::from_retained(&screen);
			let source = picker.clone();
			let action = menu::action(mtm, &button.label, move || {
				let seconds = source.date().timeIntervalSince1970() as i64;

				if let Some(screen) = shown.load() {
					screen.dismissViewControllerAnimated_completion(true, None);
				}

				if let Some(controller) = controller.load() {
					controller.finish_dialog(
						id,
						DialogAnswer {
							button: Some(index),
							text: DialogRequest::moment_text(kind, seconds),
						},
					);
				}
			});
			let button_item =
				UIBarButtonItem::initWithPrimaryAction(UIBarButtonItem::alloc(mtm), Some(&action));

			if button.role == DialogRole::Cancel {
				item.setLeftBarButtonItem(Some(&button_item));
			} else {
				item.setRightBarButtonItem(Some(&button_item));
			}
		}

		// 下へ引いて閉じると答えが届かないので、ボタンだけで閉じる。
		screen.setModalInPresentation(true);
		screen.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);

		if let Some(sheet) = screen.sheetPresentationController() {
			sheet.setDetents(&NSArray::from_retained_slice(&[
				UISheetPresentationControllerDetent::mediumDetent(mtm),
				UISheetPresentationControllerDetent::largeDetent(mtm),
			]));
		}

		*self.ivars().dialog.borrow_mut() = Some(Open {
			id,
			shown: Shown::Picker(screen.clone()),
		});
		self.top_screen()
			.presentViewController_animated_completion(&screen, true, None);
	}

	/// 色を選ぶ画面を開く。
	fn open_color(&self, request: &DialogRequest) {
		let color = ColorScreen::new(self, request);
		let screen = color.screen.clone();

		*self.ivars().dialog.borrow_mut() = Some(Open {
			id: request.id,
			shown: Shown::Color(color),
		});
		self.top_screen()
			.presentViewController_animated_completion(&screen, true, None);
	}

	/// 今いちばん手前にある画面。共有や撮影の画面の上にも出せるようにする。
	pub(super) fn top_screen(&self) -> Retained<UIViewController> {
		let mut top: Retained<UIViewController> = self.retain().into_super();

		while let Some(next) = top.presentedViewController()
			&& !next.isBeingDismissed()
		{
			top = next;
		}

		top
	}

	/// 指定した位置からメニューを開く。
	fn open_menu(&self, request: &DialogRequest) {
		let id = request.id;
		let [x, y] = request.at.unwrap_or_default();
		let menu = menu::build(
			self,
			&request.title,
			&request.buttons,
			move |controller, index| {
				controller.finish_dialog(
					id,
					DialogAnswer {
						button: Some(index),
						text: String::new(),
					},
				);
			},
		);

		// 元の要素の枠があれば、ボタンを重ねて OS に位置を決めさせる。
		let [left, top, width, height] = request.anchor.unwrap_or([x, y, 1.0, 1.0]);
		let frame = CGRect::new(
			CGPoint::new(f64::from(left), f64::from(top)),
			CGSize::new(f64::from(width), f64::from(height)),
		);
		let button = MenuButton::new(self, frame, Some(id));

		button.setMenu(Some(&menu));
		button.setShowsMenuAsPrimaryAction(true);
		button.setPreferredMenuElementOrder(UIContextMenuConfigurationElementOrder::Fixed);
		self.text_view().addSubview(&button);
		*self.ivars().dialog.borrow_mut() = Some(Open {
			id,
			shown: Shown::Menu(button.clone()),
		});
		button.performPrimaryAction();
	}

	/// 開いた表示を、アプリに答えずに閉じる。
	pub(super) fn close_dialog(&self, id: u32) {
		// 閉じる途中で答えが届くことがあるので、借用を終えてから閉じる。
		let shown = self
			.ivars()
			.dialog
			.borrow()
			.as_ref()
			.filter(|open| open.id == id)
			.map(|open| open.shown.clone());

		match shown {
			Some(Shown::Alert(alert)) => {
				alert.dismissViewControllerAnimated_completion(true, None);
			}
			Some(Shown::Picker(screen)) => {
				screen.dismissViewControllerAnimated_completion(true, None);
			}
			Some(Shown::Color(color)) => {
				color
					.screen
					.dismissViewControllerAnimated_completion(true, None);
			}
			Some(Shown::Menu(button)) => {
				if let Some(interaction) = button.contextMenuInteraction() {
					interaction.dismissMenu();
				}
			}
			None => {}
		}
	}

	/// 答えを一度だけアプリに伝える。
	pub(super) fn finish_dialog(&self, id: u32, answer: DialogAnswer) {
		let open = self
			.ivars()
			.dialog
			.borrow_mut()
			.take_if(|open| open.id == id);
		let Some(open) = open else {
			return;
		};

		if let Shown::Menu(button) = open.shown {
			button.removeFromSuperview();
		}

		self.drive(move |host| host.engine.answer_dialog(id, answer));
	}
}
