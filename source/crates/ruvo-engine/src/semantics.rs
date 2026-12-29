//! 支援技術に見せる要素の一覧を作る。

use ruvo_platform::{
	Event, JsEngine, KeyEvent, Live, NodeId, Platform, Rect, Role, SemanticsNode, SemanticsState,
	TextSystem,
};

use serde_json::{Value, json};

use crate::css::style::Display;
use crate::engine::Engine;
use crate::hit::shown_rect;
use crate::input::is_disabled;
use crate::tree::{Content, ElementData, Tree};

mod attributes;
mod encode;

pub(crate) use attributes::{has_role, is_operable, is_pressable, role_of};
pub use encode::encode_semantics;

/// 一覧を作るときに、外側の要素から引き継ぐもの。
#[derive(Clone, Copy, Default)]
struct Inherited<'a> {
	/// 外側の要素が指定した、読み上げる言語。
	language: Option<&'a str>,
	live: Live,
	/// 中の文字を名前に含めた、外側の要素の位置。
	named: Option<Rect>,
	/// 一番手前の重ねた部品の中か。
	inside: bool,
}

/// 要素に付けた名前を返す。画像では代わりの文も名前になる。
fn own_name(element: &ElementData) -> Option<&str> {
	let alternative = || match &*element.tag {
		"image" => element.text("alt"),
		"svg" => element.image.as_ref()?.title.as_deref(),
		_ => None,
	};

	element.text("aria-label").or_else(alternative)
}

/// 要素の中の、隠していない文字をつなげて返す。
fn text_of(tree: &Tree, id: NodeId) -> String {
	let node = &tree.nodes[&id];

	match &node.content {
		Content::Text(text) => {
			let parent = node.parent.and_then(|parent| tree.get(parent));

			match parent.is_some_and(|parent| parent.style.text.hidden) {
				true => String::new(),
				false => text.clone(),
			}
		}
		Content::Element(element)
			if element.flag("aria-hidden")
				|| attributes::is_decorative(element)
				|| node.style.layout.display == Display::None =>
		{
			String::new()
		}
		Content::Element(element) => {
			if let Some(name) = own_name(element).filter(|_| !node.style.text.hidden) {
				return name.to_owned();
			}

			let parts = node.children.iter().map(|child| text_of(tree, *child));

			parts.collect::<String>()
		}
	}
}

/// まとめて読む要素の名前を作る。別々の文字がつながって聞こえないよう、間に空白を入れる。
fn phrases_of(tree: &Tree, id: NodeId) -> String {
	let node = &tree.nodes[&id];
	let is_box = node.element().is_some_and(|element| {
		&*element.tag == "view" && !element.flag("aria-hidden") && own_name(element).is_none()
	});

	if !is_box || node.style.layout.display == Display::None {
		return text_of(tree, id).trim().to_owned();
	}

	let parts = node.children.iter().map(|child| phrases_of(tree, *child));

	parts
		.filter(|part| !part.is_empty())
		.collect::<Vec<_>>()
		.join(" ")
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 要素か祖先が関数を持っていれば、支援技術の操作を伝える。伝えたかを返す。
	/// 隠れた画面などの、古い一覧の要素からの操作は受け付けない。
	fn tell_accessibility(&mut self, id: NodeId, handler: &str, kind: &str) -> bool {
		if !self.semantics().iter().any(|node| node.id == id) {
			return false;
		}

		let hears = |id: &NodeId| {
			let element = self.tree.nodes[id].element();

			element.is_some_and(|element| element.flag(handler))
		};
		let Some(target) = self.tree.path(id).find(hears) else {
			return false;
		};

		self.emit(target, kind, Value::Null);
		self.settle();
		true
	}

	/// `accessibilityActions` にある操作をアプリに伝える。古い一覧の操作は受け付けない。
	pub fn accessibility_action(&mut self, id: NodeId, name: &str) -> bool {
		self.refresh_input_focus();
		let is_shown = self
			.semantics()
			.iter()
			.any(|node| node.id == id && !node.disabled);
		let element = self.tree.get(id).and_then(|node| node.element());

		if !is_shown || !element.is_some_and(|element| attributes::has_action(element, name)) {
			return false;
		}

		self.emit(id, "accessibilityaction", json!({ "actionName": name }));
		self.settle();
		true
	}

	/// VoiceOver の、2本の指のダブルタップをアプリに伝える。
	pub fn accessibility_magic_tap(&mut self, id: NodeId) -> bool {
		self.refresh_input_focus();

		self.accessibility_action(id, "magicTap")
			|| self.tell_accessibility(id, "onMagicTap", "magictap")
	}

	/// 「閉じる」を求めた要素が現在の画面の所属であり、実際に画面が変わったときだけ成功する。
	pub fn accessibility_escape(&mut self, id: NodeId) -> bool {
		self.refresh_input_focus();

		if self.accessibility_action(id, "escape")
			|| self.tell_accessibility(id, "onAccessibilityEscape", "accessibilityescape")
		{
			return true;
		}

		let Some(screen) = self.back_target() else {
			return false;
		};

		if !self.tree.path(id).any(|ancestor| ancestor == screen)
			|| !self.semantics().iter().any(|node| node.id == id)
		{
			return false;
		}

		self.go_back();
		self.back_target() != Some(screen)
	}

	/// 支援技術から要素を操作する。古い一覧の ID で非表示の要素を押さない。
	pub fn accessibility_activate(&mut self, id: NodeId) -> bool {
		self.refresh_input_focus();
		let own = self.tree.get(id).and_then(|node| node.element());

		if own.is_some_and(|element| element.flag("onAccessibilityTap"))
			&& self
				.semantics()
				.iter()
				.any(|node| node.id == id && !node.disabled)
		{
			return self.tell_accessibility(id, "onAccessibilityTap", "accessibilitytap");
		}

		if self.accessibility_action(id, "activate") {
			return true;
		}

		let target = self.semantics().into_iter().find(|node| {
			node.id == id && !node.disabled && (node.pressable || is_operable(node.role))
		});
		let mut activated = false;

		if let Some(target) = target {
			self.focus(Some(id), true);
			// フォーカスの通知中にアプリが別の画面を表示する場合がある。
			self.refresh_input_focus();
			activated = self.tree.interaction.focus == Some(id)
				&& self.semantics().iter().any(|node| node.id == id);

			if activated && target.pressable {
				self.press_button(id);
			}
		}

		self.settle();
		activated
	}

	/// 支援技術からスライダーを1段階だけ動かす。アプリのキー操作と同じ経路を使い、
	/// アプリが受け取ったかを返す。
	pub fn accessibility_adjust(&mut self, id: NodeId, increase: bool) -> bool {
		self.refresh_input_focus();

		if self.accessibility_action(id, if increase { "increment" } else { "decrement" }) {
			return true;
		}

		let slider = |node: &SemanticsNode| {
			node.id == id && matches!(node.role, Role::Slider | Role::SpinButton)
		};

		if !self.semantics().iter().any(slider) || !self.accessibility_activate(id) {
			return false;
		}

		// 左右の矢印は文字の向きで意味が変わるので、上下を使う。
		self.tap_key(if increase { "ArrowUp" } else { "ArrowDown" })
	}

	/// 支援技術から要素を開閉する。既にその状態なら何もしない。変えられたかを返す。
	///
	/// 階層のある一覧の行は、押すと選ぶだけのことがあるので、開閉に使う左右の矢印キーを送る。
	/// ほかの要素は、押すことで開閉する。
	pub fn accessibility_expand(&mut self, id: NodeId, open: bool) -> bool {
		self.refresh_input_focus();
		let found = self.semantics().into_iter().find(|node| node.id == id);
		let Some(node) = found.filter(|node| !node.disabled && node.state.expanded == Some(!open))
		else {
			return false;
		};

		if node.role != Role::TreeItem {
			return self.accessibility_activate(id);
		}

		self.focus(Some(id), true);
		// フォーカスの通知中にアプリが別の画面を表示する場合がある。
		self.refresh_input_focus();

		let is_ready = self.tree.interaction.focus == Some(id);
		let handled = is_ready && self.tap_key(if open { "ArrowRight" } else { "ArrowLeft" });

		self.settle();
		handled
	}

	/// 支援技術の操作を、キーを一度押す操作として伝える。アプリが受け取ったかを返す。
	fn tap_key(&mut self, name: &str) -> bool {
		let event = |down| {
			Event::Key(KeyEvent {
				down,
				key: name.into(),
				code: name.into(),
				repeat: false,
				modifiers: Default::default(),
			})
		};
		let handled = self.handle(event(true));

		self.handle(event(false));
		handled
	}

	/// 画面にある、読み上げや操作の対象を、表示の順に返す。
	pub fn semantics(&self) -> Vec<SemanticsNode> {
		let mut result = Vec::new();
		let modal = crate::modal::top_modal(&self.tree);
		let root = self.tree.root.map(|root| (root, Inherited::default()));
		let mut stack: Vec<(NodeId, Inherited<'_>)> = root.into_iter().collect();

		while let Some((id, mut inherited)) = stack.pop() {
			let node = &self.tree.nodes[&id];
			let Some(element) = node.element() else {
				continue;
			};

			if element.flag("aria-hidden") || node.style.layout.display == Display::None {
				continue;
			}

			inherited.language = element.text("lang").or(inherited.language);
			inherited.live = attributes::live_of(element).unwrap_or(inherited.live);
			inherited.inside |= modal == Some(id);
			// 後ろの要素は読ませない。自動で読み上げる知らせだけは残す。
			let reachable = modal.is_none() || inherited.inside || inherited.live != Live::Off;
			// 隠した要素の中にも、見える要素を置ける。
			let role = attributes::shown_role(element)
				.filter(|_| reachable && !node.style.text.hidden)
				// 外側の名前に含めた文字は、もう一度読まない。
				.filter(|role| inherited.named.is_none() || is_operable(*role));

			if let Some(role) = role {
				let node = self.semantics_node(id, element, role, &inherited);
				let bounds = node.bounds;

				result.push(node);

				// 入れ物の名前は中の文字を含まないので、中の要素は引き続き読む。
				if !attributes::is_container(role) {
					if !attributes::may_contain_controls(role) {
						continue;
					}

					inherited.named = Some(bounds);
				}
			}

			let children = self.reading_order(id);

			stack.extend(children.into_iter().rev().map(|child| (child, inherited)));
		}

		result
	}

	/// 要素の中を読む順を返す。`accessibilityOrder` があれば、そこに書いた要素だけを順に読む。
	/// `aria-modal` の要素があれば、その兄弟は読まない。
	fn reading_order(&self, id: NodeId) -> Vec<NodeId> {
		let node = &self.tree.nodes[&id];
		let element = node.element();

		if let Some(order) = element.and_then(|element| element.text("accessibilityOrder")) {
			let names: Vec<String> = serde_json::from_str(order).unwrap_or_default();
			let found = names.iter().filter_map(|name| self.tree.find_id(name));

			return found.filter(|found| self.is_readable(*found, id)).collect();
		}

		let is_modal = |child: &&NodeId| {
			let child = &self.tree.nodes[*child];

			child.style.layout.display != Display::None
				&& (child.element()).is_some_and(|child| child.flag("aria-modal"))
		};

		match node.children.iter().rev().find(is_modal) {
			Some(modal) => vec![*modal],
			None => node.children.clone(),
		}
	}

	/// `id` が `ancestor` の中にあり、間に読み上げから外した要素がないかを返す。
	fn is_readable(&self, id: NodeId, ancestor: NodeId) -> bool {
		let hides = |id: NodeId| {
			let node = &self.tree.nodes[&id];

			node.style.layout.display == Display::None
				|| (node.element()).is_some_and(|element| element.flag("aria-hidden"))
		};
		let mut path = self.tree.path(id).skip(1);

		id != ancestor
			&& path
				.find(|outer| *outer == ancestor || hides(*outer))
				.is_some_and(|outer| outer == ancestor)
	}

	/// `aria-labelledby` が指す要素の文字を返す。空白で区切って複数を書ける。
	fn label_by_id(&self, element: &ElementData) -> Option<String> {
		let names = element.text("aria-labelledby")?.split_whitespace();
		let labels = names.filter_map(|name| {
			let label = text_of(&self.tree, self.tree.find_id(name)?);

			Some(label.trim().to_owned())
		});
		let label = labels.collect::<Vec<_>>().join(" ");

		(!label.is_empty()).then_some(label)
	}

	/// 1つの要素の読み上げ情報を作る。
	fn semantics_node(
		&self,
		id: NodeId,
		element: &ElementData,
		role: Role,
		inherited: &Inherited<'_>,
	) -> SemanticsNode {
		let named = match element.text("aria-label") {
			Some(_) => None,
			None => self.label_by_id(element),
		};
		let label = match role {
			_ if named.is_some() => named.unwrap_or_default(),
			Role::TextInput => {
				let label = element.text("aria-label").or(element.text("placeholder"));

				label.unwrap_or_default().to_owned()
			}
			_ => match own_name(element) {
				Some(label) => label.to_owned(),
				None if role == Role::Group => phrases_of(&self.tree, id),
				None => text_of(&self.tree, id).trim().to_owned(),
			},
		};

		let secret = crate::hints::is_secure(element);
		let value = match role {
			Role::TextInput => element
				.editor
				.as_ref()
				.filter(|_| !secret)
				.map(|e| e.text()),
			_ => element.text("aria-valuetext"),
		};

		let own = shown_rect(&self.tree, id);
		// 段落の一部になった要素は自分の枠を持たない。
		let is_inline = own.width == 0.0 && own.height == 0.0;

		SemanticsNode {
			id,
			role,
			label,
			value: value.map(str::to_owned),
			bounds: inherited.named.filter(|_| is_inline).unwrap_or(own),
			focused: self.tree.interaction.focus == Some(id),
			disabled: is_disabled(&self.tree, id) || element.flag("aria-disabled"),
			// 役割がなくても、フォーカスできると指定した要素と、支援技術で押したときの
			// 関数を持つ要素は押せる。
			pressable: is_pressable(role)
				|| role == Role::Group && element.flag("focusable")
				|| role != Role::TextInput
					&& (element.flag("onAccessibilityTap")
						|| attributes::has_action(element, "activate")),
			state: SemanticsState {
				language: inherited.language.map(str::to_owned),
				..attributes::state_of(element, role, inherited.live)
			},
		}
	}
}
