//! TS の `MacOS.setToolbar` が決める、ウィンドウの上のツールバー。
//!
//! ボタン、選択肢の並び、検索欄、余白を NSToolbar の標準の部品で並べる。押した項目は
//! ruvo/mac-os の受け取り口に知らせる。

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::{
	NSSearchField, NSSearchToolbarItem, NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode,
	NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem, NSToolbarItemGroup,
	NSToolbarItemGroupSelectionMode, NSToolbarItemIdentifier, NSToolbarSpaceItemIdentifier,
	NSUserInterfaceItemIdentification, NSWindowToolbarStyle,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString};
use ruvo_platform::DeviceError;
use serde_json::{Value, json};

use super::features::{list, optional, symbol, text};
use super::view::HostView;

/// 並べる項目の種類。
#[derive(Clone, Debug, PartialEq)]
enum Kind {
	Button,
	/// 選択肢の文字と、選んでいる番号。
	Segments(Vec<String>, Option<usize>),
	/// 検索欄。文字は何も入れていないときの説明。
	Search(Option<String>),
	Space,
	FlexibleSpace,
}

/// 並べる項目。
#[derive(Clone, Debug, PartialEq)]
struct Item {
	/// 余白では空。
	id: String,
	label: String,
	tooltip: Option<String>,
	disabled: bool,
	/// SF Symbols の指定を含む、届いたままの値。
	source: Value,
	kind: Kind,
}

/// 表示しているツールバー。代理は弱く参照されるので、一緒に持つ。
pub struct Toolbar {
	_delegate: Retained<ToolbarDelegate>,
}

/// 項目と、操作の届け先。
struct Contents {
	view: Weak<HostView>,
	items: Vec<Item>,
}

ruvo_host_apple::guarded_class!(
	/// AppKit に項目を渡し、操作を受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Contents]
	struct ToolbarDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for ToolbarDelegate {}

	// SAFETY: 引数の型と順序は AppKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl NSToolbarDelegate for ToolbarDelegate {
		/// 項目を作る。
		#[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
		fn item(
			&self,
			_toolbar: &NSToolbar,
			identifier: &NSToolbarItemIdentifier,
			_inserted: bool,
		) -> Option<Retained<NSToolbarItem>> {
			self.make(identifier)
		}

		/// 最初に並べる項目。
		#[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
		fn default_items(
			&self,
			_toolbar: &NSToolbar,
		) -> Retained<NSArray<NSToolbarItemIdentifier>> {
			self.identifiers()
		}

		/// 並べられる項目。
		#[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
		fn allowed_items(
			&self,
			_toolbar: &NSToolbar,
		) -> Retained<NSArray<NSToolbarItemIdentifier>> {
			self.identifiers()
		}
	}

	/// 項目の操作。
	impl ToolbarDelegate {
		/// ボタンが押されたか、選択肢が選ばれた。
		// SAFETY: 項目に登録した引数一個のセレクター。送り手はどちらも NSToolbarItem である。
		#[unsafe(method(ruvoToolbarPressed:))]
		fn pressed(&self, item: &NSToolbarItem) {
			let id = item.itemIdentifier().to_string();
			let index = item
				.downcast_ref::<NSToolbarItemGroup>()
				.map(|group| group.selectedIndex());

			self.send("toolbar", &json!({ "id": id, "index": index }));
		}

		/// 検索欄の文字が変わった。
		// SAFETY: 検索欄に登録した引数一個のセレクター。
		#[unsafe(method(ruvoToolbarSearched:))]
		fn searched(&self, field: &NSSearchField) {
			let id = field.identifier().map(|id| id.to_string());

			self.send(
				"toolbarSearch",
				&json!({ "id": id, "text": field.stringValue().to_string() }),
			);
		}
	}
);

/// 届いた値から項目を読む。
fn read(source: &Value) -> Result<Item, DeviceError> {
	let space = |kind| Item {
		id: String::new(),
		label: String::new(),
		tooltip: None,
		disabled: false,
		source: Value::Null,
		kind,
	};

	match source.as_str() {
		Some("space") => return Ok(space(Kind::Space)),
		Some("flexibleSpace") => return Ok(space(Kind::FlexibleSpace)),
		Some(_) => return Err(DeviceError::Invalid),
		None => {}
	}

	let kind = match optional(source, "type")?.unwrap_or("button") {
		"button" => Kind::Button,
		"segments" => {
			let labels = list(source, "options")?
				.iter()
				.map(|label| label.as_str().map(str::to_owned))
				.collect::<Option<Vec<_>>>()
				.filter(|labels| !labels.is_empty())
				.ok_or(DeviceError::Invalid)?;
			let selected = source
				.get("selected")
				.and_then(Value::as_u64)
				.and_then(|index| usize::try_from(index).ok())
				.filter(|index| *index < labels.len());

			Kind::Segments(labels, selected)
		}
		"search" => Kind::Search(optional(source, "placeholder")?.map(str::to_owned)),
		_ => return Err(DeviceError::Invalid),
	};

	Ok(Item {
		id: text(source, "id")?.to_owned(),
		label: optional(source, "label")?.unwrap_or_default().to_owned(),
		tooltip: optional(source, "tooltip")?.map(str::to_owned),
		disabled: source.get("disabled") == Some(&Value::Bool(true)),
		source: source.clone(),
		kind,
	})
}

impl ToolbarDelegate {
	/// 並べる順の名前。
	fn identifiers(&self) -> Retained<NSArray<NSToolbarItemIdentifier>> {
		let names: Vec<Retained<NSString>> = self
			.ivars()
			.items
			.iter()
			.map(|item| match item.kind {
				// SAFETY: AppKit が用意する定数で、変更されない。
				Kind::Space => unsafe { NSToolbarSpaceItemIdentifier }.retain(),
				// SAFETY: 上と同じ。
				Kind::FlexibleSpace => unsafe { NSToolbarFlexibleSpaceItemIdentifier }.retain(),
				_ => NSString::from_str(&item.id),
			})
			.collect();

		NSArray::from_retained_slice(&names)
	}

	/// 名前の合う項目を作る。余白は AppKit が作る。
	fn make(&self, identifier: &NSString) -> Option<Retained<NSToolbarItem>> {
		let name = identifier.to_string();
		let item = self.ivars().items.iter().find(|item| item.id == name)?;
		let mtm = self.mtm();
		let label = NSString::from_str(&item.label);
		let native: Retained<NSToolbarItem> = match &item.kind {
			Kind::Button => {
				let native =
					NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), identifier);
				let image = symbol(&item.source, &item.label).ok().flatten();

				native.setBordered(true);

				// 絵柄がなければ、文字をボタンの中に出す。
				if image.is_none() {
					native.setTitle(&label);
				}

				native.setImage(image.as_deref());
				native
			}
			Kind::Segments(labels, selected) => {
				let titles: Vec<_> = labels
					.iter()
					.map(|label| NSString::from_str(label))
					.collect();
				let titles = NSArray::from_retained_slice(&titles);
				// SAFETY: 送り手を1つ受け取る、このクラスのメソッドである。相手は弱く参照される。
				let group = unsafe {
					NSToolbarItemGroup::groupWithItemIdentifier_titles_selectionMode_labels_target_action(
						identifier,
						&titles,
						NSToolbarItemGroupSelectionMode::SelectOne,
						Some(&titles),
						Some(self),
						Some(sel!(ruvoToolbarPressed:)),
						mtm,
					)
				};

				group.setSelectedIndex(selected.map_or(-1, |index| index as isize));
				group.into_super()
			}
			Kind::Search(placeholder) => {
				let native = NSSearchToolbarItem::initWithItemIdentifier(
					NSSearchToolbarItem::alloc(mtm),
					identifier,
				);
				let field = native.searchField();

				field.setIdentifier(Some(identifier));
				field.setSendsSearchStringImmediately(true);

				if let Some(placeholder) = placeholder {
					field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
				}

				// SAFETY: 送り手を1つ受け取る、このクラスのメソッドである。相手は弱く参照される。
				unsafe {
					field.setTarget(Some(self));
					field.setAction(Some(sel!(ruvoToolbarSearched:)));
				}

				native.into_super()
			}
			Kind::Space | Kind::FlexibleSpace => return None,
		};

		if matches!(item.kind, Kind::Button) {
			// SAFETY: 送り手を1つ受け取る、このクラスのメソッドである。相手は弱く参照される。
			unsafe {
				native.setTarget(Some(self));
				native.setAction(Some(sel!(ruvoToolbarPressed:)));
			}
		}

		native.setLabel(&label);
		native.setPaletteLabel(&label);
		native.setToolTip(item.tooltip.as_deref().map(NSString::from_str).as_deref());
		// 使えるかどうかはアプリが決める。
		native.setAutovalidates(false);
		native.setEnabled(!item.disabled);
		Some(native)
	}

	/// 操作をアプリに知らせる。
	fn send(&self, name: &str, data: &Value) {
		if let Some(view) = self.ivars().view.load() {
			view.emit_feature(name, data);
		}
	}
}

impl HostView {
	/// ツールバーを置き換える。項目がなければ外す。
	pub(super) fn set_toolbar(&self, args: &Value) -> Result<(), DeviceError> {
		let window = self.window().ok_or(DeviceError::Unavailable)?;
		let items = list(args, "items")?
			.iter()
			.map(read)
			.collect::<Result<Vec<_>, _>>()?;

		// 名前が重なると、AppKit は片方しか並べない。
		for (at, item) in items.iter().enumerate() {
			if !item.id.is_empty() && items[..at].iter().any(|other| other.id == item.id) {
				return Err(DeviceError::Invalid);
			}

			symbol(&item.source, &item.label)?;
		}

		if items.is_empty() {
			window.setToolbar(None);
			self.ivars().features.borrow_mut().toolbar = None;
			return Ok(());
		}

		let mtm = self.mtm();
		let shows_labels = args.get("labels") == Some(&Value::Bool(true));
		let delegate = ToolbarDelegate::alloc(mtm).set_ivars(Contents {
			view: Weak::from_retained(&self.retain()),
			items,
		});
		// SAFETY: NSObject の init の形と一致する。
		let delegate: Retained<ToolbarDelegate> = unsafe { msg_send![super(delegate), init] };
		let toolbar = NSToolbar::initWithIdentifier(
			NSToolbar::alloc(mtm),
			&NSString::from_str("ruvo.toolbar"),
		);

		toolbar.setAllowsUserCustomization(false);
		toolbar.setDisplayMode(if shows_labels {
			NSToolbarDisplayMode::IconAndLabel
		} else {
			NSToolbarDisplayMode::IconOnly
		});
		toolbar.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
		window.setToolbarStyle(NSWindowToolbarStyle::Unified);
		// 前の代理は、新しいツールバーに替えてから手放す。
		window.setToolbar(Some(&toolbar));
		self.ivars().features.borrow_mut().toolbar = Some(Toolbar {
			_delegate: delegate,
		});
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 種類ごとに読み、知らない種類と名前のない項目は断る。
	#[test]
	fn reads_items() {
		assert_eq!(read(&json!("space")).unwrap().kind, Kind::Space);
		assert_eq!(read(&json!({ "id": "a" })).unwrap().kind, Kind::Button);
		assert_eq!(
			read(&json!({ "type": "segments", "id": "s", "options": ["日", "週"], "selected": 1 }))
				.unwrap()
				.kind,
			Kind::Segments(vec!["日".to_owned(), "週".to_owned()], Some(1))
		);
		assert!(read(&json!({ "type": "segments", "id": "s" })).is_err());
		assert!(read(&json!({ "type": "knob", "id": "k" })).is_err());
		assert!(read(&json!({ "label": "A" })).is_err());
	}
}
