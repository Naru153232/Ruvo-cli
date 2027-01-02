//! OS が長押しやボタンから開くメニューの中身を読み、開閉を要素に伝える。
//!
//! iOS のメニューは OS が長押しを受けて開き、開く前にその場で中身を尋ねる。JS を待てないので、
//! SDK が中身を属性で先に渡しておく。選んだ項目は、閉じ終えてから要素に伝える。

use serde_json::{Value, json};

use super::input_available;
use crate::engine::Engine;
use crate::hit::{hit, shown_rect};
use crate::paint::{boxes, paint_subtree};
use ruvo_platform::{
	DialogButton, JsEngine, NodeId, Platform, Point, Rect, Scene, Size, TextSystem,
};

/// ある位置で開くメニュー。
pub struct ContextMenu {
	pub node: NodeId,
	pub title: String,
	pub items: Vec<DialogButton>,
	/// プレビューにする要素の、画面の上の枠。
	pub rect: Rect,
	/// 要素の角を左上から時計回りに並べた半径。長押しの前後で同じ輪郭を使う。
	pub radii: [Size; 4],
	/// プレビュー自体を押して操作できるか。
	pub preview_press: bool,
}

impl ContextMenu {
	/// SDK が渡した JSON を読む。空の文字列は、ほかの方法でメニューを出す要素の印。
	pub fn read_items(text: &str) -> Option<(String, Vec<DialogButton>)> {
		let value: Value = serde_json::from_str(text).ok()?;
		let items = value["items"].as_array()?;

		if items.is_empty() || items.len() > crate::dialog::MAX_BUTTONS {
			return None;
		}

		let items = items
			.iter()
			.map(crate::dialog::button)
			.collect::<Option<Vec<_>>>()?;
		let title = value["title"].as_str().unwrap_or_default().to_owned();

		Some((title, items))
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// `point` で開くメニューを返す。一番内側の ContextMenu だけを見る。
	pub fn context_menu_at(&self, point: Point) -> Option<ContextMenu> {
		let mut at = hit(&self.tree, point);

		while let Some(id) = at {
			let node = self.tree.get(id)?;
			let text = node
				.element()
				.and_then(|element| element.text("ruvoContextMenu"));

			if let Some(text) = text {
				if !input_available(&self.tree, id) {
					return None;
				}

				let (title, mut items) = ContextMenu::read_items(text)?;

				self.resolve_menu_icons(&mut items);

				let rect = shown_rect(&self.tree, id);
				let mut radii = boxes::outer_shape(&node.style, rect).radii;
				// メニューが透明なラッパーのときは、同じ枠を占める直下のカードの角を使う。
				if radii == [Size::default(); 4]
					&& let [child] = node.children.as_slice()
					&& let Some(card) = self.tree.get(*child)
					&& shown_rect(&self.tree, *child) == rect
				{
					radii = boxes::outer_shape(&card.style, rect).radii;
				}

				return Some(ContextMenu {
					node: id,
					title,
					items,
					rect,
					radii,
					preview_press: node.element()?.flag("ruvoMenuPreviewPress"),
				});
			}

			at = node.parent;
		}

		None
	}

	/// メニューの要素の中で、`preview` を指定した中身を描く。指定がなければ `None`。
	pub fn context_menu_preview(&mut self, id: NodeId) -> Option<Scene> {
		let mut left = self.tree.get(id)?.children.clone();

		while let Some(at) = left.pop() {
			let node = self.tree.get(at)?;

			if let Some(element) = node.element() {
				// 中にある別の ContextMenu の中身は使わない。
				if element.text("ruvoContextMenu").is_some() {
					continue;
				}

				if element.flag("ruvoMenuPreview") {
					let now = self.platform.now();
					let painter = self.painter(now, Vec::new());

					return paint_subtree(painter, at);
				}
			}

			left.extend_from_slice(&node.children);
		}

		None
	}

	/// OS のメニューを開いたことを、要素に伝える。
	pub fn context_menu_opened(&mut self, id: NodeId) {
		self.deliver(id, "menuopen", json!({}));
		self.settle();
	}

	/// プレビューの押下は項目の選択や外側の押下と区別する。
	pub fn context_menu_preview_pressed(&mut self, id: NodeId) {
		self.deliver(id, "menuclose", json!({ "index": null, "preview": true }));
		self.settle();
	}

	/// OS のメニューを閉じたことと、選んだ項目の番号を要素に伝える。
	pub fn context_menu_closed(&mut self, id: NodeId, index: Option<usize>) {
		self.deliver(id, "menuclose", json!({ "index": index }));
		self.settle();
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::DialogRole;

	/// 長押しとボタンで同じ順と属性を使い、空のメニューを作らない。
	#[test]
	fn menu_items_keep_order_and_attributes() {
		let text = r#"{"title":"操作","items":[
			{"label":"一覧","checked":true},
			{"label":"削除","separatorBefore":true,"icon":"<svg/>","disabled":true,"destructive":true}
		]}"#;
		let (title, items) = ContextMenu::read_items(text).unwrap();

		assert_eq!(title, "操作");
		assert_eq!(items.len(), 2);
		assert_eq!(items[0].label, "一覧");
		assert!(items[0].checked && !items[0].disabled);
		assert_eq!(items[1].role, DialogRole::Destructive);
		assert!(items[1].separator_before);
		assert_eq!(items[1].icon, "<svg/>");
		assert!(items[1].disabled && !items[1].checked);
		assert!(ContextMenu::read_items(r#"{"items":[]}"#).is_none());
		assert!(ContextMenu::read_items("[").is_none());
	}
}
