//! OS のボタンと、押すと候補のメニューを開くボタン。

use std::cell::Cell;
use std::rc::Rc;

use objc2::rc::{Retained, Weak};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, Message, sel};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
	NSLineBreakMode, UIButton, UIButtonConfiguration, UIButtonConfigurationIndicator,
	UIContextMenuConfigurationElementOrder, UIControlEvents, UIMenu, UIMenuElement,
	UIMenuElementState, UIView,
};
use ruvo_engine::ContextMenu;
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport};

use super::{Change, Moment, Part, listen, measured, ui_color};
use crate::ios::controller::RootController;
use crate::ios::menu;

/// 高さを測るときと、大きさが分からないときの高さ。
const HEIGHT: f64 = 35.0;

/// 見せ方の名前に合う設定を作る。iOS 26 以降は OS のガラスにする。
fn configuration(variant: &str, mtm: MainThreadMarker) -> Retained<UIButtonConfiguration> {
	let has_glass = UIButtonConfiguration::class()
		.class_method(sel!(prominentGlassButtonConfiguration))
		.is_some();
	let configuration = match (variant, has_glass) {
		("bordered", true) => UIButtonConfiguration::glassButtonConfiguration(mtm),
		("bordered", false) => UIButtonConfiguration::borderedButtonConfiguration(mtm),
		("prominent", true) => UIButtonConfiguration::prominentGlassButtonConfiguration(mtm),
		("prominent", false) => UIButtonConfiguration::borderedProminentButtonConfiguration(mtm),
		_ => UIButtonConfiguration::plainButtonConfiguration(mtm),
	};

	configuration.setTitleLineBreakMode(NSLineBreakMode::ByTruncatingTail);
	configuration
}

/// 設定からボタンを作る。
fn button(configuration: &UIButtonConfiguration) -> Retained<UIButton> {
	UIButton::buttonWithConfiguration_primaryAction(configuration, None)
}

/// 文字を入れる。同じなら触れない。
fn retitle(view: &UIButton, title: &str) {
	let Some(configuration) = view.configuration() else {
		return;
	};
	let title = NSString::from_str(title);

	if configuration.title().as_deref() != Some(&*title) {
		configuration.setTitle(Some(&title));
		view.setConfiguration(Some(&configuration));
	}
}

/// ボタンの見せ方ごとの高さと、メニューのボタンの高さを返す。幅は文字に合わせてアプリが決める。
pub fn supported(mtm: MainThreadMarker) -> Vec<ControlSupport> {
	let height = |variant| {
		let view = button(&configuration(variant, mtm));

		retitle(&view, "A");
		measured(&view, 0.0, CGSize::new(0.0, HEIGHT)).height as f32
	};
	// 同じ設定のメニューボタンを測り直さない。
	let plain = height("");
	let bordered = height("bordered");
	let prominent = height("prominent");
	let entry = |kind, variant, height| ControlSupport {
		kind,
		variant,
		width: 0.0,
		height,
		options: &["tint"],
	};

	vec![
		entry(ControlKind::Button, "", plain),
		entry(ControlKind::Button, "bordered", bordered),
		entry(ControlKind::Button, "prominent", prominent),
		entry(ControlKind::Button, "menu-plain", plain),
		entry(ControlKind::Button, "menu-bordered", bordered),
		entry(ControlKind::Button, "menu-prominent", prominent),
		entry(ControlKind::Select, "", plain),
	]
}

/// OS のボタン。
pub struct Press {
	view: Retained<UIButton>,
}

impl Press {
	/// ボタンを作る。
	pub fn new(owner: &RootController, variant: &str) -> Self {
		let mtm = owner.mtm();
		let view = button(&configuration(variant, mtm));

		listen(
			&view,
			owner,
			sel!(ruvoControlChanged:),
			UIControlEvents::TouchUpInside,
		);

		Self { view }
	}
}

impl Part for Press {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// ガラスは tintColor だけだと文字を黒か白にする。削除の色は設定にも渡す。
	fn update(&self, control: &Control, change: Change<'_>) {
		if change.last.and_then(|last| last.tint) != control.tint
			&& let Some(look) = self.view.configuration()
		{
			let color = ui_color(control.tint);

			if control.variant == "prominent" {
				look.setBaseBackgroundColor(color.as_deref());
			} else {
				look.setBaseForegroundColor(color.as_deref());
			}

			self.view.setConfiguration(Some(&look));
		}

		retitle(&self.view, control.items.first().map_or("", String::as_str));
	}

	/// 押したことを返す。
	fn event(&self) -> Option<ControlEvent> {
		Some(ControlEvent::Change(1.0))
	}
}

/// 押したボタンから直接開くメニュー。OS が押下から開閉の動きまでを扱う。
pub struct Dropdown {
	view: Retained<menu::MenuButton>,
}

impl Dropdown {
	/// 開く直前に SDK が選択時の処理を覚える。閉じる通知は MenuButton が送る。
	pub fn new(owner: &RootController, variant: &str) -> Self {
		let view = menu::MenuButton::new(owner, CGRect::ZERO, None);

		view.setConfiguration(Some(&configuration(variant, owner.mtm())));
		view.setShowsMenuAsPrimaryAction(true);

		if objc2::available!(ios = 16.0, ..) {
			view.setPreferredMenuElementOrder(UIContextMenuConfigurationElementOrder::Fixed);
		}

		Self { view }
	}
}

impl Part for Dropdown {
	/// ボタンのビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 長押しメニューと共通の指定を読む。開閉やほかの部品の更新では作り直さない。
	fn update(&self, control: &Control, change: Change<'_>) {
		if change.last.is_none_or(|last| last.items != control.items) {
			retitle(&self.view, control.items.first().map_or("", String::as_str));
		}

		if change.last.is_some_and(|last| last.text == control.text) {
			return;
		}

		let items = ContextMenu::read_items(&control.text).map(|(title, buttons)| {
			menu::build(&*self.view, &title, &buttons, menu::MenuButton::choose)
		});

		self.view.setMenu(items.as_deref());
	}
}

/// 押すと候補のメニューを開くボタン。
pub struct Select {
	view: Retained<UIButton>,
	controller: Weak<RootController>,
	/// 今メニューで印の付いている番号。UIKit は選んだときに自分で印を移す。
	marked: Rc<Cell<Option<usize>>>,
}

impl Select {
	/// 候補のないボタンを作る。
	pub fn new(owner: &RootController) -> Self {
		let mtm = owner.mtm();
		let configuration = configuration("", mtm);

		configuration.setIndicator(UIButtonConfigurationIndicator::Popup);

		let view = button(&configuration);

		view.setShowsMenuAsPrimaryAction(true);

		Self {
			view,
			controller: Weak::from_retained(&owner.retain()),
			marked: Rc::default(),
		}
	}

	/// 候補の一つを作る。
	fn item(&self, index: usize, label: &str, mtm: MainThreadMarker) -> Retained<UIMenuElement> {
		let (controller, marked) = (self.controller.clone(), Rc::clone(&self.marked));
		let view = Weak::from_retained(&self.view);
		let action = menu::action(mtm, label, move || {
			marked.set(Some(index));

			if let Some((controller, view)) = controller.load().zip(view.load()) {
				controller.control_moved(&view, Moment::Changed);
			}
		});

		if self.marked.get() == Some(index) {
			action.setState(UIMenuElementState::On);
		}

		action.into_super()
	}
}

impl Part for Select {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 候補と、選んだ番号を合わせる。
	fn update(&self, control: &Control, change: Change<'_>) {
		let index = (control.value.filter(|value| *value >= 0.0))
			.map(|value| value as usize)
			.filter(|index| *index < control.items.len());
		let is_same =
			|last: &Control| last.items == control.items && last.placeholder == control.placeholder;

		if self.marked.get() == index && change.last.is_some_and(is_same) {
			return;
		}

		self.marked.set(index);

		let mtm = MainThreadMarker::from(&*self.view);
		let items: Vec<_> = (control.items.iter().enumerate())
			.map(|(index, label)| self.item(index, label, mtm))
			.collect();

		// 選んだ候補を文字にする設定では、どれも選んでいないと UIKit が先頭を選ぶ。
		self.view
			.setChangesSelectionAsPrimaryAction(index.is_some());
		self.view.setMenu(Some(&UIMenu::menuWithChildren(
			&NSArray::from_retained_slice(&items),
			mtm,
		)));
		retitle(
			&self.view,
			index.map_or(&control.placeholder, |index| &control.items[index]),
		);
	}

	/// 選んだ番号を返す。
	fn event(&self) -> Option<ControlEvent> {
		self.marked
			.get()
			.map(|index| ControlEvent::Change(index as f32))
	}
}
