//! Canvas 上の要素を UIKit の支援技術に公開し、VoiceOver の操作を Engine に渡す。
//! 表示の更新では識別子と役割が同じ要素を再利用して、読み上げの位置を保つ。

use std::collections::HashMap;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
	NSArray, NSAttributedString, NSAttributedStringKey, NSDictionary, NSLocale, NSNumber, NSString,
};
use objc2_ui_kit::{
	NSObjectUIAccessibility, NSObjectUIAccessibilityAction, NSObjectUIAccessibilityContainer,
	UIAccessibilityAnnouncementNotification, UIAccessibilityCustomAction, UIAccessibilityElement,
	UIAccessibilityIdentification, UIAccessibilityLayoutChangedNotification,
	UIAccessibilityPostNotification, UIAccessibilityTraitAdjustable, UIAccessibilityTraitButton,
	UIAccessibilityTraitHeader, UIAccessibilityTraitImage, UIAccessibilityTraitLink,
	UIAccessibilityTraitNotEnabled, UIAccessibilityTraitSearchField, UIAccessibilityTraitSelected,
	UIAccessibilityTraitStaticText, UIView,
};
use ruvo_platform::{Lifecycle, Live, NodeId, Role, SemanticsNode};
use ruvo_shell_ios::speech::{self, Words};

use super::controller::RootController;
use super::host::IosEngine;
use super::text_view::TextView;

/// コンテナーが要素を所有するため、逆向きには弱参照だけを置く。
#[derive(Clone)]
struct Target {
	view: Weak<TextView>,
	id: NodeId,
}

impl Target {
	/// 操作できる画面を返す。破棄された後と、前面にない間は `None`。
	fn controller(&self) -> Option<Retained<RootController>> {
		self.view
			.load()
			.and_then(|view| view.ivars().controller.load())
			.filter(|controller| controller.ivars().lifecycle.get() == Lifecycle::Active)
	}

	/// 現在の画面を確認してから操作する。完了時にビューやコントローラーを保持し続けない。
	///
	/// ほかの処理の途中で届いた操作は列に入り、結果が分からない。受け取ったと答え、VoiceOver が
	/// 代わりのタップを送って二重に動かさないようにする。
	fn perform(&self, action: impl FnOnce(&mut IosEngine, NodeId) -> bool + 'static) -> bool {
		let id = self.id;

		self.controller().is_some_and(|controller| {
			controller
				.in_order(move |screen| screen.drive_now(|host| action(&mut host.engine, id)))
				.is_none_or(|handled| handled.unwrap_or(false))
		})
	}

	/// 値を1段階動かす。VoiceOver はこの直後に値を読むので、次の描画を待たずに伝える。
	fn adjust(&self, action: impl FnOnce(&mut IosEngine, NodeId) -> bool + 'static) {
		let Some(controller) = self.controller() else {
			return;
		};
		let id = self.id;

		controller.in_order(move |screen| {
			let nodes = screen
				.drive_now(|host| action(&mut host.engine, id).then(|| host.engine.semantics()));

			if let Some(nodes) = nodes.flatten() {
				screen.text_view().sync_accessibility(nodes);
			}
		});
	}
}

ruvo_host_apple::guarded_class!(
	/// 読み上げ中の「閉じる」と、ボタンや入力欄のダブルタップを受ける代理。
	// SAFETY: UIKit のメインスレッド上で作成、操作、解放し、親の初期化規則を守る。
	#[unsafe(super(UIAccessibilityElement))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct ActionElement;

	impl ActionElement {
		/// 画面の変更や終了の後に届いた操作は、要素が有効な間だけ受け入れる。
		// SAFETY: UIKit が所有する代理をメインスレッドの呼び出し中だけ借用する。
		// 引数を取らない BOOL のメソッドで、参照の受け渡しはない。
		#[unsafe(method(accessibilityActivate))]
		fn activate(&self) -> bool {
			self.ivars().perform(IosEngine::accessibility_activate)
		}

		/// ラベルを読み上げている場合も、その要素が属する画面から戻れる。
		// SAFETY: 引数なしで BOOL を返す UIKit の操作。所有者とビューはメインスレッドで
		// 呼び出し中だけ保持し、破棄後は弱参照から復元できないので失敗を返す。
		#[unsafe(method(accessibilityPerformEscape))]
		fn escape(&self) -> bool {
			self.ivars().perform(IosEngine::accessibility_escape)
		}

		/// 2本の指でのダブルタップ。再生と停止のような、画面の主な操作に使う。
		// SAFETY: accessibilityPerformEscape と同じ。
		#[unsafe(method(accessibilityPerformMagicTap))]
		fn magic_tap(&self) -> bool {
			self.ivars().perform(IosEngine::accessibility_magic_tap)
		}

		/// スライダーの上へのスワイプ。値を1段階増やす。
		// SAFETY: 引数も戻り値もない UIKit の操作。借用の条件は accessibilityActivate と同じ。
		#[unsafe(method(accessibilityIncrement))]
		fn increment(&self) {
			self.ivars().adjust(|engine, id| engine.accessibility_adjust(id, true));
		}

		/// スライダーの下へのスワイプ。値を1段階減らす。
		// SAFETY: accessibilityIncrement と同じ。
		#[unsafe(method(accessibilityDecrement))]
		fn decrement(&self) {
			self.ivars().adjust(|engine, id| engine.accessibility_adjust(id, false));
		}
	}
);

/// Engine から前回届いた表示と、それに対応する UIKit の要素。
#[derive(Default)]
pub struct Accessibility {
	last: Vec<SemanticsNode>,
	items: HashMap<NodeId, Retained<UIAccessibilityElement>>,
}

/// 編集中の通常の入力欄には本物の UITextInput を使う。非公開の値は渡さない。
fn editing(node: &SemanticsNode) -> bool {
	node.role == Role::TextInput && node.focused && !node.disabled && node.value.is_some()
}

/// 読み上げ用の代理要素を作り、操作は弱参照から描画面へ戻す。
fn create(
	container: &UIView,
	view: &TextView,
	node: &SemanticsNode,
) -> Retained<UIAccessibilityElement> {
	let this = ActionElement::alloc(view.mtm()).set_ivars(Target {
		view: Weak::from_retained(&view.retain()),
		id: node.id,
	});
	// SAFETY: メインスレッドで生存中の UIView を親の指定初期化子に渡す。
	// 生成した要素の所有権は Retained が受け取り、ビューが表示している間だけ保持する。
	let item: Retained<ActionElement> =
		unsafe { msg_send![super(this), initWithAccessibilityContainer: container] };

	item.into_super()
}

/// VoiceOver の「アクション」に並べる、アプリが用意した操作を作る。
fn custom_actions(
	view: &TextView,
	node: &SemanticsNode,
) -> Option<Retained<NSArray<UIAccessibilityCustomAction>>> {
	if node.disabled || node.state.actions.is_empty() {
		return None;
	}

	let target = Target {
		view: Weak::from_retained(&view.retain()),
		id: node.id,
	};
	let actions = node.state.actions.iter().map(|action| {
		let (target, name) = (target.clone(), action.name.clone());
		let handler = RcBlock::new(move |_: NonNull<UIAccessibilityCustomAction>| {
			ruvo_host_apple::callback(|| {
				let name = name.clone();

				Bool::new(target.perform(move |engine, id| engine.accessibility_action(id, &name)))
			})
		});

		// SAFETY: 初期化子がブロックを複製して保持し、UIKit はメインスレッドから呼ぶ。
		// ブロックはビューを弱参照でだけ持つので、循環しない。
		unsafe {
			UIAccessibilityCustomAction::initWithName_actionHandler(
				UIAccessibilityCustomAction::alloc(view.mtm()),
				&NSString::from_str(&action.label),
				RcBlock::as_ptr(&handler),
			)
		}
	});

	Some(NSArray::from_retained_slice(&actions.collect::<Vec<_>>()))
}

/// 座標はコンテナー基準のポイント。UIKit がスクリーンの向きと拡大率を適用する。
fn update(view: &TextView, item: &UIAccessibilityElement, node: &SemanticsNode, words: &Words) {
	let mtm = view.mtm();
	let state = &node.state;
	let identifier = state.identifier.as_deref().map(NSString::from_str);
	let language = state.language.as_deref().map(NSString::from_str);

	item.setAccessibilityIdentifier(identifier.as_deref());
	item.setAccessibilityLanguage(language.as_deref(), mtm);
	item.setAccessibilityCustomActions(custom_actions(view, node).as_deref(), mtm);
	item.setIsAccessibilityElement(true);
	item.setAccessibilityLabel(Some(&NSString::from_str(&node.label)));
	let value = speech::value(node, words).map(|value| NSString::from_str(&value));

	item.setAccessibilityValue(value.as_deref());
	let hint = speech::hint(node, words).map(|hint| NSString::from_str(&hint));

	item.setAccessibilityHint(hint.as_deref());
	let rect = node.bounds;

	item.setAccessibilityFrameInContainerSpace(CGRect::new(
		CGPoint::new(rect.x.into(), rect.y.into()),
		CGSize::new(rect.width.into(), rect.height.into()),
	));
	// SAFETY: すべて UIKit が定義する不変の定数で、メインスレッドから読み込む。
	let traits = unsafe {
		let role = match node.role {
			Role::Button
			| Role::TextInput
			| Role::Checkbox
			| Role::Radio
			| Role::Switch
			| Role::Tab
			| Role::MenuItem
			| Role::ComboBox
			// UIKit に階層のある一覧の役割はない。開閉と選択は、値と「選択中」で伝える。
			| Role::TreeItem => UIAccessibilityTraitButton,
			Role::Link => UIAccessibilityTraitLink,
			Role::Heading => UIAccessibilityTraitHeader,
			Role::Slider | Role::SpinButton => UIAccessibilityTraitAdjustable,
			Role::Search => UIAccessibilityTraitSearchField,
			Role::Text
			| Role::ProgressBar
			| Role::Dialog
			| Role::TabList
			| Role::RadioGroup
			| Role::List
			| Role::ListItem
			| Role::Menu
			| Role::ToolBar
			| Role::Tree
			| Role::Group => UIAccessibilityTraitStaticText,
			Role::Image => UIAccessibilityTraitImage,
		};
		let adjustable = if state.adjustable {
			UIAccessibilityTraitAdjustable
		} else {
			0
		};
		let disabled = if node.disabled {
			UIAccessibilityTraitNotEnabled
		} else {
			0
		};
		let selected = if speech::is_selected(node) {
			UIAccessibilityTraitSelected
		} else {
			0
		};

		role | adjustable | disabled | selected
	};

	item.setAccessibilityTraits(traits);
}

/// フォーカスを動かさずに読み上げる。急ぎでなければ、いまの読み上げの後に続ける。
///
/// 新しい優先度の指定は iOS 17 以降にしかないため、iOS 15 から使える指定を選ぶ。
#[allow(deprecated)]
fn announce(text: &str, live: Live) {
	// SAFETY: 定数の参照は UIKit が用意し、変更されない。
	let key = unsafe { objc2_ui_kit::UIAccessibilitySpeechAttributeQueueAnnouncement };
	let queue = NSNumber::new_bool(live == Live::Polite);
	let attributes =
		NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[key], &[queue.as_ref()]);
	// SAFETY: このキーの値は真偽値の NSNumber と決められており、そのとおりに渡している。
	let text =
		unsafe { NSAttributedString::new_with_attributes(&NSString::from_str(text), &attributes) };

	// SAFETY: この通知の引数は文字列か属性付き文字列で、メインスレッドから呼ぶ。
	unsafe {
		UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, Some(&text));
	}
}

impl TextView {
	/// 描画が完了した要素を表示順に並べる。表示外になったものはこの更新で解放する。
	pub fn sync_accessibility(&self, mut nodes: Vec<SemanticsNode>) {
		let Some(container) = self.superview() else {
			return;
		};

		nodes.retain(|n| n.role != Role::Image || !n.label.is_empty());
		let mut state = self.ivars().accessibility.borrow_mut();

		if nodes == state.last {
			return;
		}

		let last = std::mem::take(&mut state.last);
		let mut items = std::mem::take(&mut state.items);
		let changed = nodes
			.iter()
			.map(|n| (n.id, n.role, editing(n)))
			.ne(last.iter().map(|n| (n.id, n.role, editing(n))));
		let previous: HashMap<_, _> = last.iter().map(|n| (n.id, n)).collect();
		let mut news = Vec::new();
		let language = NSLocale::preferredLanguages().firstObject();
		let words = speech::words(&language.map(|name| name.to_string()).unwrap_or_default());

		for node in &nodes {
			let before = previous
				.get(&node.id)
				.copied()
				.filter(|n| n.role == node.role);
			let item = before
				.and_then(|_| items.remove(&node.id))
				.unwrap_or_else(|| create(&container, self, node));

			if before != Some(node) {
				update(self, &item, node, words);
			}

			// 最初の画面は、変化ではないので知らせない。
			if !last.is_empty()
				&& let Some(text) = speech::announcement(before, node, words)
			{
				news.push((text, node.state.live));
			}

			state.items.insert(node.id, item);
		}

		let editor = nodes
			.iter()
			.find(|n| editing(n))
			.map(|n| state.items[&n.id].clone());

		state.last = nodes;
		drop(state);

		if editor.is_some() || last.iter().any(editing) {
			self.expose_editor(editor.as_deref());
		}

		if changed {
			self.refresh_accessibility();
		}

		for (text, live) in news {
			announce(&text, live);
		}
	}

	/// 編集中はキーボードの入力先と同じビューに、対象欄の範囲、名前、公開可能な値を与える。
	fn expose_editor(&self, editor: Option<&UIAccessibilityElement>) {
		let mtm = self.mtm();

		self.setIsAccessibilityElement(editor.is_some(), mtm);
		self.setAccessibilityLabel(
			editor.and_then(|item| item.accessibilityLabel()).as_deref(),
			mtm,
		);
		self.setAccessibilityValue(
			editor.and_then(|item| item.accessibilityValue()).as_deref(),
			mtm,
		);

		self.setAccessibilityIdentifier(
			editor
				.and_then(|item| item.accessibilityIdentifier())
				.as_deref(),
		);
		self.setAccessibilityLanguage(
			editor
				.and_then(|item| item.accessibilityLanguage(mtm))
				.as_deref(),
			mtm,
		);
		self.setAccessibilityCustomActions(
			editor
				.and_then(|item| item.accessibilityCustomActions(mtm))
				.as_deref(),
			mtm,
		);

		if let Some(item) = editor {
			self.setAccessibilityFrame(item.accessibilityFrame(), mtm);
		}
	}

	/// 表示先の切り替え時は元の画面の項目を公開せず、新しい描画で代理要素を作り直す。
	pub fn reset_accessibility_container(&self) {
		let previous = self.ivars().accessibility.take();
		if previous.last.iter().any(editing) {
			self.expose_editor(None);
		}
		self.refresh_accessibility();
	}

	/// 画面構成が変わったとき、診断用の UILabel も一緒に読み上げ対象にする。
	pub fn refresh_accessibility(&self) {
		let Some(container) = self.superview() else {
			return;
		};
		let elements = {
			let state = self.ivars().accessibility.borrow();
			let status = self.ivars().status.borrow();
			#[cfg(feature = "development")]
			let welcome = self.ivars().welcome.borrow();
			let mut items: Vec<&AnyObject> = Vec::with_capacity(state.last.len() + 1);

			if let Some(label) = status.as_ref() {
				items.push(label);
			}

			#[cfg(feature = "development")]
			if let Some(welcome) = welcome.as_ref() {
				items.push(welcome.label());
			}

			for node in &state.last {
				if editing(node) {
					items.push(self);
				} else {
					items.push(&state.items[&node.id]);
				}
			}

			NSArray::from_slice(&items)
		};

		// SAFETY: メインスレッドで配列が保持する UIKit 要素だけを渡す。通知は引数なしでよい。
		unsafe {
			container.setAccessibilityElements(Some(&elements), self.mtm());
			UIAccessibilityPostNotification(UIAccessibilityLayoutChangedNotification, None);
		}
	}
}
