//! SDK が送るメニューを読み、選ばれた項目をアプリに伝える。

use ruvo_platform::{JsEngine, Menu, MenuItem, Platform, Shortcut, TextSystem};
use serde_json::{Value, json};

use crate::Engine;
use crate::window::is_title;

/// メニューの数と、1つのメニューに並べる項目の数の上限。
const MAX_MENUS: usize = 32;
const MAX_ITEMS: usize = 256;

/// すべての項目が正しいメニューだけを受け付ける。1つでも形が違えば `None`。
pub(super) fn parse(value: &Value) -> Option<Vec<Menu>> {
	let menus = value.as_array().filter(|menus| menus.len() <= MAX_MENUS)?;

	menus.iter().map(menu).collect()
}

/// メニュー1つ分を読む。
fn menu(value: &Value) -> Option<Menu> {
	let items = value.get("items")?.as_array();
	let items = items.filter(|items| items.len() <= MAX_ITEMS)?;
	let items = items.iter().map(|item| match item {
		Value::Null => Some(None),
		item => self::item(item).map(Some),
	});

	Some(Menu {
		title: title(value)?,
		before_edit: value.get("beforeEdit")?.as_bool()?,
		items: items.collect::<Option<_>>()?,
	})
}

/// 選べる項目を読む。
fn item(value: &Value) -> Option<MenuItem> {
	let flag = |name: &str| value.get(name)?.as_bool();
	let shortcut = match value.get("key")? {
		Value::Null => None,
		Value::String(key) => {
			let mut characters = key.chars();
			let key = characters.next().filter(|key| !key.is_control())?;

			if characters.next().is_some() {
				return None;
			}

			Some(Shortcut {
				key,
				shift: flag("shift")?,
				alt: flag("alt")?,
			})
		}
		_ => return None,
	};

	Some(MenuItem {
		id: value.get("id")?.as_u64()?.try_into().ok()?,
		title: title(value)?,
		shortcut,
		disabled: flag("disabled")?,
		checked: flag("checked")?,
	})
}

/// 表示する名前を読む。
fn title(value: &Value) -> Option<String> {
	let title = value.get("title")?.as_str()?;

	is_title(title).then(|| title.to_owned())
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 利用者がアプリのメニューの項目を選んだことを伝える。ボタンの押下と同じく扱う。
	pub fn select_menu(&mut self, id: u32) {
		self.emit(0, "menu", json!({ "id": id }));
		self.settle();
	}
}
