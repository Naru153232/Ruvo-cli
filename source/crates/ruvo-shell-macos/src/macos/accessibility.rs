//! 共通の読み上げ情報を AppKit の要素に変換する。
//!
//! ボタン、入力欄、スライダーへの操作を Engine に渡し、表示が変わっても同じ要素を再利用する。

use std::collections::HashMap;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_app_kit::{
	NSAccessibility, NSAccessibilityAnnouncementKey,
	NSAccessibilityAnnouncementRequestedNotification, NSAccessibilityButtonRole,
	NSAccessibilityCheckBoxRole, NSAccessibilityComboBoxRole, NSAccessibilityCustomAction,
	NSAccessibilityElement, NSAccessibilityFocusedUIElementChangedNotification,
	NSAccessibilityImageRole, NSAccessibilityIncrementorRole,
	NSAccessibilityLayoutChangedNotification, NSAccessibilityLinkRole, NSAccessibilityMenuItemRole,
	NSAccessibilityOutlineRowSubrole, NSAccessibilityPostNotification,
	NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityPriorityKey,
	NSAccessibilityPriorityLevel, NSAccessibilityProgressIndicatorRole,
	NSAccessibilityRadioButtonRole, NSAccessibilityRowRole, NSAccessibilitySliderRole,
	NSAccessibilityStaticTextRole, NSAccessibilitySwitchSubrole, NSAccessibilityTabButtonSubrole,
	NSAccessibilityTextFieldRole, NSAccessibilityToggleSubrole,
	NSAccessibilityValueChangedNotification,
};
use objc2_foundation::{
	NSArray, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString, ns_string,
};
use ruvo_platform::{Checked, NodeId, Role, SemanticsNode};
use ruvo_shell_macos::announce::{Announcement, announcements};
use ruvo_shell_macos::{focus, geometry};

use super::host::Host;
use super::view::HostView;

/// ビューは OS への要素一覧を所有する。逆向きには弱参照だけを持つ。
#[derive(Clone)]
struct Target {
	view: Weak<HostView>,
	id: NodeId,
}

impl Target {
	/// 現在も表示中の要素だけを操作し、アプリが受け取ったら画面を描き直す。
	///
	/// ほかの処理の途中で届いた操作は列に入り、結果が分からない。受け取ったと答え、支援技術が
	/// 代わりのクリックを送って二重に動かさないようにする。
	fn perform(&self, action: impl FnOnce(&mut Host, NodeId) -> bool + 'static) -> bool {
		let id = self.id;

		self.view.load().is_some_and(|view| {
			let handled = view.in_order(move |view| {
				let handled = view.drive_now(|host| action(host, id)).unwrap_or(false);

				if handled {
					view.draw();
				}

				handled
			});

			handled.unwrap_or(true)
		})
	}

	/// 押したことを伝える。
	fn press(&self) -> bool {
		self.perform(|host, id| host.engine.accessibility_activate(id))
	}

	/// 値を1段階だけ動かす。
	fn adjust(&self, increase: bool) -> bool {
		self.perform(move |host, id| host.engine.accessibility_adjust(id, increase))
	}
}

ruvo_host_apple::guarded_class!(
	/// 支援技術の押下を受ける、ボタンと入力欄の代理。
	// SAFETY: NSAccessibilityElement の初期化と所有規則を守り、AppKit のメインスレッドだけで使う。
	#[unsafe(super(NSAccessibilityElement))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct ActionElement;

	impl ActionElement {
		/// 現在も表示中で有効な要素だけが押下を受け取る。
		#[unsafe(method(accessibilityPerformPress))]
		fn press(&self) -> bool {
			self.ivars().press()
		}
	}
);

ruvo_host_apple::guarded_class!(
	/// 支援技術の増減も受ける、スライダーの代理。
	///
	/// 増減のメソッドがあるだけで操作できる要素とみなされるので、ボタンとは別のクラスにする。
	// SAFETY: NSAccessibilityElement の初期化と所有規則を守り、AppKit のメインスレッドだけで使う。
	#[unsafe(super(NSAccessibilityElement))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct SliderElement;

	impl SliderElement {
		/// 押下を受け取る。
		#[unsafe(method(accessibilityPerformPress))]
		fn press(&self) -> bool {
			self.ivars().press()
		}

		/// 値を増やす。
		#[unsafe(method(accessibilityPerformIncrement))]
		fn increment(&self) -> bool {
			self.ivars().adjust(true)
		}

		/// 値を減らす。
		#[unsafe(method(accessibilityPerformDecrement))]
		fn decrement(&self) -> bool {
			self.ivars().adjust(false)
		}
	}
);

/// 直前の情報と AppKit の代理。要素 ID が消えたときに参照も解放する。
#[derive(Default)]
pub struct Accessibility {
	nodes: Vec<SemanticsNode>,
	/// 枠を計算したときのビューの高さ。下端が基準なので、変わると全要素の枠も変わる。
	height: f64,
	items: HashMap<NodeId, Retained<NSAccessibilityElement>>,
}

/// 要素を作り直すかを決める特徴。
///
/// 一度伝えた状態の種類は取り消せないので、種類が変わったら新しい要素にする。
fn kind(node: &SemanticsNode) -> (NodeId, Role, [bool; 5]) {
	let state = &node.state;

	(
		node.id,
		node.role,
		[
			node.pressable,
			state.adjustable,
			state.checked.is_some(),
			state.selected.is_some(),
			state.expanded.is_some(),
		],
	)
}

/// 必要な要素だけに押下と増減の機能を付ける。
fn create(view: &HostView, node: &SemanticsNode) -> Retained<NSAccessibilityElement> {
	let target = Target {
		view: Weak::from_retained(&view.retain()),
		id: node.id,
	};
	let element = if node.state.adjustable {
		let this = SliderElement::alloc(view.mtm()).set_ivars(target);
		// SAFETY: 親の init は追加引数がなく、初期化済みの同じ型を所有権付きで返す。
		let item: Retained<SliderElement> = unsafe { msg_send![super(this), init] };

		item.into_super()
	} else if node.pressable || node.role == Role::TextInput {
		let this = ActionElement::alloc(view.mtm()).set_ivars(target);
		// SAFETY: 親の init は追加引数がなく、初期化済みの同じ型を所有権付きで返す。
		let item: Retained<ActionElement> = unsafe { msg_send![super(this), init] };

		item.into_super()
	} else {
		NSAccessibilityElement::new()
	};
	let is_toggle = node.role == Role::Button && node.state.checked.is_some();

	// SAFETY: role と subrole は AppKit の不変定数。親は同じスレッド上で要素を所有する NSView。
	unsafe {
		element.setAccessibilityParent(Some(view));
		element.setAccessibilityRole(Some(match node.role {
			Role::Text => NSAccessibilityStaticTextRole,
			Role::Button if is_toggle => NSAccessibilityCheckBoxRole,
			Role::Button => NSAccessibilityButtonRole,
			Role::TextInput => NSAccessibilityTextFieldRole,
			Role::Image => NSAccessibilityImageRole,
			Role::Link => NSAccessibilityLinkRole,
			// 同じ値の定数は新しい OS だけにあり、参照すると古い OS で起動できない。
			Role::Heading => ns_string!("AXHeading"),
			Role::Checkbox | Role::Switch => NSAccessibilityCheckBoxRole,
			Role::Radio | Role::Tab => NSAccessibilityRadioButtonRole,
			Role::Slider => NSAccessibilitySliderRole,
			Role::SpinButton => NSAccessibilityIncrementorRole,
			Role::MenuItem => NSAccessibilityMenuItemRole,
			Role::ComboBox => NSAccessibilityComboBoxRole,
			Role::ProgressBar => NSAccessibilityProgressIndicatorRole,
			Role::TreeItem => NSAccessibilityRowRole,
			// 要素は平らに並べて渡すので、行を持たない Outline にはせず、名前だけを読む。
			Role::Dialog
			| Role::TabList
			| Role::RadioGroup
			| Role::List
			| Role::ListItem
			| Role::Menu
			| Role::ToolBar
			| Role::Search
			| Role::Tree
			| Role::Group => NSAccessibilityStaticTextRole,
		}));

		match node.role {
			Role::Button if is_toggle => {
				element.setAccessibilitySubrole(Some(NSAccessibilityToggleSubrole));
			}
			Role::Switch => element.setAccessibilitySubrole(Some(NSAccessibilitySwitchSubrole)),
			Role::Tab => element.setAccessibilitySubrole(Some(NSAccessibilityTabButtonSubrole)),
			Role::TreeItem => {
				element.setAccessibilitySubrole(Some(NSAccessibilityOutlineRowSubrole));
			}
			_ => {}
		}
	}

	element.setAccessibilityElement(true);
	element
}

/// 役割に合った値を作る。文字は NSString、オンとオフや量は NSNumber にする。
fn value(node: &SemanticsNode) -> Option<Retained<AnyObject>> {
	let state = &node.state;

	match node.role {
		Role::Text => Some(NSString::from_str(&node.label).into()),
		// 見出しの値は、文字ではなく深さを表す。
		Role::Heading => {
			let level = state.level.map(|level| NSNumber::new_isize(level.into()));

			level.map(Into::into)
		}
		// パスワードの値は常に空になっている。
		Role::TextInput => {
			let text = node.value.as_deref().map(NSString::from_str);

			text.map(Into::into)
		}
		Role::Tab => {
			let selected = state.selected.map(isize::from).map(NSNumber::new_isize);

			selected.map(Into::into)
		}
		Role::Button | Role::Checkbox | Role::Switch | Role::Radio => {
			let checked = state.checked.map(|checked| {
				NSNumber::new_isize(match checked {
					Checked::False => 0,
					Checked::True => 1,
					Checked::Mixed => 2,
				})
			});

			checked.map(Into::into)
		}
		Role::Slider | Role::ProgressBar | Role::SpinButton => {
			let now = state.range.and_then(|range| range.now);

			now.map(|now| NSNumber::new_f32(now).into())
		}
		_ => None,
	}
}

/// 画面内の座標は親ビュー基準で渡す。ウィンドウの移動は AppKit が処理する。
///
/// `height` は親ビューの高さ。支援技術向けの枠だけは左下が原点なので、上下を直して渡す。
fn update(view: &HostView, item: &NSAccessibilityElement, node: &SemanticsNode, height: f64) {
	let rect = node.bounds;
	let bottom = geometry::from_bottom(rect.y.into(), rect.height.into(), height);

	item.setAccessibilityFrameInParentSpace(NSRect::new(
		NSPoint::new(rect.x.into(), bottom),
		NSSize::new(rect.width.into(), rect.height.into()),
	));
	item.setAccessibilityEnabled(!node.disabled);
	item.setAccessibilityFocused(node.focused);

	// 文字の内容は値として伝える。名前にも入れると、二重に読み上げられる。
	if node.role != Role::Text {
		item.setAccessibilityLabel(Some(&NSString::from_str(&node.label)));
	}

	// SAFETY: 役割ごとに AppKit が求める型の値を渡す。必要な参照は AppKit が保持する。
	unsafe { item.setAccessibilityValue(value(node).as_deref()) };
	update_state(item, node);
	update_actions(view, item, node);
}

/// 自動テスト用の名前と、アプリが用意した操作を渡す。
fn update_actions(view: &HostView, item: &NSAccessibilityElement, node: &SemanticsNode) {
	let identifier = node.state.identifier.as_deref().map(NSString::from_str);
	let target = Target {
		view: Weak::from_retained(&view.retain()),
		id: node.id,
	};
	let actions = node.state.actions.iter().map(|action| {
		let (target, name) = (target.clone(), action.name.clone());
		// AppKit がブロックを保持する。ビューは弱参照なので、循環しない。
		let handler = RcBlock::new(move || {
			Bool::new(ruvo_host_apple::callback(|| {
				let name = name.clone();

				target.perform(move |host, id| host.engine.accessibility_action(id, &name))
			}))
		});

		NSAccessibilityCustomAction::initWithName_handler(
			NSAccessibilityCustomAction::alloc(),
			&NSString::from_str(&action.label),
			Some(&handler),
		)
	});
	let actions: Vec<_> = actions.filter(|_| !node.disabled).collect();

	item.setAccessibilityIdentifier(identifier.as_deref());
	item.setAccessibilityCustomActions(Some(&NSArray::from_retained_slice(&actions)));
}

/// 補足、選択、開閉、量の範囲を渡す。その状態を持たない要素には、開閉などを伝えない。
fn update_state(item: &NSAccessibilityElement, node: &SemanticsNode) {
	let state = &node.state;
	let help = state.description.as_deref().map(NSString::from_str);

	item.setAccessibilityHelp(help.as_deref());

	if let Some(selected) = state.selected {
		item.setAccessibilitySelected(selected);
	}

	if let Some(expanded) = state.expanded {
		item.setAccessibilityExpanded(expanded);
	}

	// 一覧の行の深さと開閉は、専用の属性でも伝える。深さは0から数える。
	if node.role == Role::TreeItem {
		let level = state.level.unwrap_or(1).saturating_sub(1);

		item.setAccessibilityDisclosureLevel(level.into());

		if let Some(expanded) = state.expanded {
			item.setAccessibilityDisclosed(expanded);
		}
	}

	if matches!(
		node.role,
		Role::Slider | Role::ProgressBar | Role::SpinButton
	) {
		let text = node.value.as_deref().map(NSString::from_str);
		let min = state.range.map(|range| NSNumber::new_f32(range.min));
		let max = state.range.map(|range| NSNumber::new_f32(range.max));

		item.setAccessibilityValueDescription(text.as_deref());

		// SAFETY: 量の範囲は、値と同じ NSNumber で渡す。
		unsafe {
			item.setAccessibilityMinValue(min.as_deref().map(|min| &**min as &AnyObject));
			item.setAccessibilityMaxValue(max.as_deref().map(|max| &**max as &AnyObject));
		}
	}
}

/// 支援技術が値として扱う内容が変わったかを返す。
fn is_value_changed(before: &SemanticsNode, after: &SemanticsNode) -> bool {
	let (old, new) = (&before.state, &after.state);

	before.label != after.label
		|| before.value != after.value
		|| old.checked != new.checked
		|| old.selected != new.selected
		|| old.range != new.range
}

impl HostView {
	/// 描画後に読み上げ情報を反映する。値だけ変わるときは読み上げ位置を維持する。
	pub fn sync_accessibility(&self) {
		let events = &self.ivars().events;
		let Some(nodes) = events.with_host(self, |host| host.engine.semantics()) else {
			return;
		};
		let height = self.bounds().size.height;
		let mut state = self.ivars().accessibility.borrow_mut();
		let resized = state.height != height;

		if state.nodes == nodes && !resized {
			return;
		}

		state.height = height;
		let previous = std::mem::take(&mut state.nodes);
		let mut old = std::mem::take(&mut state.items);
		let by_id: HashMap<_, _> = previous.iter().map(|node| (node.id, node)).collect();
		let layout_changed = previous.iter().map(kind).ne(nodes.iter().map(kind));
		let focused = nodes.iter().find(|node| node.focused);
		// 要素を作り直したときも、支援技術には新しい要素を知らせる。
		let is_focus_moved = focus::moved(&previous, &nodes).is_some()
			|| focused
				.zip(previous.iter().find(|node| node.focused))
				.is_some_and(|(now, before)| kind(now) != kind(before));
		let spoken = announcements(&previous, &nodes);
		let mut changed = Vec::new();

		for node in &nodes {
			let before = by_id
				.get(&node.id)
				.copied()
				.filter(|n| kind(n) == kind(node));
			let item = before
				.and_then(|_| old.remove(&node.id))
				.unwrap_or_else(|| create(self, node));

			if resized || before != Some(node) {
				update(self, &item, node, height);

				if before.is_some_and(|before| is_value_changed(before, node)) {
					changed.push(item.clone());
				}
			}

			state.items.insert(node.id, item);
		}

		state.nodes = nodes;
		drop(state);

		if layout_changed {
			self.refresh_accessibility_children();
		}

		for item in changed {
			// SAFETY: メインスレッドで、変更された生存中の要素と AppKit の定数を渡す。
			unsafe {
				NSAccessibilityPostNotification(&item, NSAccessibilityValueChangedNotification)
			};
		}

		if is_focus_moved {
			let target = self.focused_element();

			// SAFETY: メインスレッドで、生存中の要素かこのビューと、AppKit の定数を渡す。
			unsafe {
				NSAccessibilityPostNotification(
					&target,
					NSAccessibilityFocusedUIElementChangedNotification,
				);
			}
		}

		for announcement in &spoken {
			self.announce(announcement);
		}
	}

	/// フォーカスを移さずに読み上げてもらう。
	fn announce(&self, announcement: &Announcement) {
		let Some(window) = self.window() else {
			return;
		};
		let priority = if announcement.urgent {
			NSAccessibilityPriorityLevel::High
		} else {
			NSAccessibilityPriorityLevel::Medium
		};
		let text = NSString::from_str(&announcement.text);
		let priority = NSNumber::new_isize(priority.0);
		let values: [&AnyObject; 2] = [&text, &priority];

		// SAFETY: メインスレッドで、生存中のウィンドウと AppKit の定数を渡す。値は、読み上げる
		// 文が NSString、優先度が NSNumber で、AppKit が求める型と一致する。
		unsafe {
			let keys = [NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey];
			let info = NSDictionary::from_slices(&keys, &values);

			NSAccessibilityPostNotificationWithUserInfo(
				&window,
				NSAccessibilityAnnouncementRequestedNotification,
				Some(&info),
			);
		}
	}

	/// キーボードの操作を受ける要素を返す。どの要素も受けていなければ、このビューを返す。
	pub fn focused_element(&self) -> Retained<AnyObject> {
		// 読み上げ情報を作り直している間に聞かれたら、このビューで答える。
		let Ok(state) = self.ivars().accessibility.try_borrow() else {
			return self.retain().into();
		};

		focus::focused(&state.nodes)
			.and_then(|id| state.items.get(&id).cloned())
			.map_or_else(|| self.retain().into(), Into::into)
	}

	/// ネイティブの診断ラベルがあれば、アプリの要素より前に読み上げる。
	pub fn refresh_accessibility_children(&self) {
		let children = {
			let state = self.ivars().accessibility.borrow();
			let status = self.ivars().status.borrow();
			let mut children: Vec<&AnyObject> = Vec::with_capacity(state.nodes.len() + 1);

			if let Some(label) = status.as_ref() {
				children.push(label);
			}

			for node in &state.nodes {
				children.push(&state.items[&node.id]);
			}

			NSArray::from_slice(&children)
		};

		// SAFETY: 子はメインスレッドで作成した NSAccessibility 対応オブジェクトで、配列が保持する。
		unsafe {
			self.setAccessibilityChildren(Some(&children));
			NSAccessibilityPostNotification(self, NSAccessibilityLayoutChangedNotification);
		}
	}
}
