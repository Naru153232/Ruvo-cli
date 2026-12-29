//! 画面上部のメニュー。
//!
//! 主な機能
//! - 終了、非表示、しまう、閉じる
//! - アプリが決めたメニューの追加
//! - 取り消す、やり直す、切り取り、コピー、ペースト、すべてを選択
//!
//! 編集の項目は、入力を受けているビューの同名のメソッドを呼ぶ。

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
	NSApplication, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem,
};
use objc2_foundation::NSString;
use ruvo_platform::{Menu, MenuItem};

use super::view::HostView;

/// 項目の名前、呼び出すメソッド、Command と組み合わせるキー。
type Item<'a> = (&'a str, Sel, &'a str);

/// メニューを作って表示する。`name` は利用者に見せるアプリの名前。
pub fn install(mtm: MainThreadMarker, name: &str) {
	let bar = NSMenu::new(mtm);
	// 日本語以外の利用者には英語で表示する。
	let japanese = super::prefers_japanese();
	let pick = |ja: &'static str, en: &'static str| if japanese { ja } else { en };
	let (hide, quit) = if japanese {
		(format!("{name} を隠す"), format!("{name} を終了"))
	} else {
		(format!("Hide {name}"), format!("Quit {name}"))
	};
	let app: [Item; 2] = [(&hide, sel!(hide:), "h"), (&quit, sel!(terminate:), "q")];
	let edit: [Item; 6] = [
		(pick("取り消す", "Undo"), sel!(undo:), "z"),
		// 大文字のキーは、Shift も一緒に押すことを表す。
		(pick("やり直す", "Redo"), sel!(redo:), "Z"),
		(pick("切り取り", "Cut"), sel!(cut:), "x"),
		(pick("コピー", "Copy"), sel!(copy:), "c"),
		(pick("ペースト", "Paste"), sel!(paste:), "v"),
		(pick("すべてを選択", "Select All"), sel!(selectAll:), "a"),
	];
	let window: [Item; 2] = [
		(pick("しまう", "Minimize"), sel!(performMiniaturize:), "m"),
		(pick("閉じる", "Close"), sel!(performClose:), "w"),
	];

	add(&bar, name, &app, mtm);
	add(&bar, pick("編集", "Edit"), &edit, mtm);
	let window = add(&bar, pick("ウインドウ", "Window"), &window, mtm);
	let app = NSApplication::sharedApplication(mtm);

	app.setMainMenu(Some(&bar));
	app.setWindowsMenu(Some(&window));
}

/// 1つのメニューを加える。
fn add(bar: &NSMenu, title: &str, items: &[Item], mtm: MainThreadMarker) -> Retained<NSMenu> {
	let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));

	for (title, action, key) in items {
		let (title, key) = (NSString::from_str(title), NSString::from_str(key));

		// SAFETY: どのメソッドも送り手を1つ受け取る形で、存在しなければ項目が無効になる。
		unsafe { menu.addItemWithTitle_action_keyEquivalent(&title, Some(*action), &key) };
	}

	let holder = NSMenuItem::new(mtm);

	holder.setSubmenu(Some(&menu));
	bar.addItem(&holder);
	menu
}

impl HostView {
	/// アプリが加えたメニューを置き換える。「編集」の前後に、指定の順で並べる。
	pub fn set_menu(&self, menus: &[Menu]) {
		let mtm = self.mtm();
		let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else {
			return;
		};
		let mut holders = self.ivars().menus.borrow_mut();

		for holder in holders.drain(..) {
			bar.removeItem(&holder);
		}

		// 先頭はアプリの名前のメニューで、末尾は「ウインドウ」である。
		let mut front = 1;

		for menu in menus {
			let holder = self.app_menu(menu);

			if menu.before_edit {
				bar.insertItem_atIndex(&holder, front);
				front += 1;
			} else {
				bar.insertItem_atIndex(&holder, bar.numberOfItems() - 1);
			}

			holders.push(holder);
		}
	}

	/// アプリのメニュー1つ分を作る。
	fn app_menu(&self, menu: &Menu) -> Retained<NSMenuItem> {
		let mtm = self.mtm();
		let title = NSString::from_str(&menu.title);
		let list = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);

		// 使えるかどうかはアプリが決める。
		list.setAutoenablesItems(false);

		for item in &menu.items {
			match item {
				Some(item) => list.addItem(&self.app_item(item)),
				None => list.addItem(&NSMenuItem::separatorItem(mtm)),
			}
		}

		let holder = NSMenuItem::new(mtm);

		holder.setSubmenu(Some(&list));
		holder
	}

	/// 選ぶと、このビューに番号を知らせる項目を作る。
	fn app_item(&self, item: &MenuItem) -> Retained<NSMenuItem> {
		let key = item.shortcut.map(|shortcut| shortcut.key.to_string());
		let key = NSString::from_str(&key.unwrap_or_default());
		// SAFETY: selectAppMenuItem: は項目を1つ受け取る、このクラスのメソッドである。
		let native = unsafe {
			NSMenuItem::initWithTitle_action_keyEquivalent(
				NSMenuItem::alloc(self.mtm()),
				&NSString::from_str(&item.title),
				Some(sel!(selectAppMenuItem:)),
				&key,
			)
		};

		if let Some(shortcut) = item.shortcut {
			let mut modifiers = NSEventModifierFlags::Command;

			modifiers.set(NSEventModifierFlags::Shift, shortcut.shift);
			modifiers.set(NSEventModifierFlags::Option, shortcut.alt);
			native.setKeyEquivalentModifierMask(modifiers);
		}

		// SAFETY: 項目は対象を弱く参照する。対象のビューは、呼ばれるメソッドを実装している。
		unsafe { native.setTarget(Some(self)) };
		native.setTag(item.id as isize);
		native.setEnabled(!item.disabled);

		if item.checked {
			native.setState(NSControlStateValueOn);
		}

		native
	}
}
