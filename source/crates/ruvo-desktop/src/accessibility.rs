//! 共通の読み上げ情報を AccessKit の木に直す。Windows と Linux のホストが共有する。
//!
//! 主な機能
//! - Engine の要素を AccessKit の木に直す
//! - 支援技術からの押下、値の増減、文字の入力を Engine に渡す
//!
//! OS とのやり取りは、各ホストが AccessKit の OS 別のクレートで行う。

use accesskit::{
	Action, ActionData, ActionRequest, Affine, CustomAction, Node, NodeId, Rect, TreeUpdate,
};
use accesskit::{Live as NativeLive, Role as NativeRole, Toggled, TreeId, TreeInfo};
use ruvo_engine::EditCommand;
use ruvo_platform::{Checked, Live, Role, SemanticsNode};

use crate::Host;

/// ウィンドウ全体。Engine の番号は1から始まる。
pub const ROOT: NodeId = NodeId(0);
/// ホストが重ねて描く説明。JS の安全な整数より大きいので、Engine の番号とは重ならない。
pub const STATUS: NodeId = NodeId(u64::MAX);

/// 木を作るのに使う値。同じなら渡し直さない。
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
	pub nodes: Vec<SemanticsNode>,
	/// ホストが重ねて表示している説明。
	pub status: Option<String>,
	pub title: String,
	/// 論理ピクセル1つあたりの物理ピクセル数。
	pub scale: f64,
}

impl Snapshot {
	/// Engine の今の要素から作る。
	pub fn read(host: &Host, status: Option<String>, title: String, scale: f64) -> Self {
		Self {
			nodes: host.engine.semantics(),
			status,
			title,
			scale,
		}
	}

	/// 前に渡した内容と比べて、渡す更新を作る。同じなら木を作り直さない。
	pub fn update(&self, last: Option<&Snapshot>) -> TreeUpdate {
		if last == Some(self) {
			unchanged(self)
		} else {
			tree(self)
		}
	}
}

/// 支援技術からの操作を Engine に渡す。画面にない要素は Engine が断る。
pub fn perform(host: &mut Host, request: &ActionRequest) {
	let id = request.target_node.0;

	if [ROOT, STATUS].contains(&request.target_node) {
		return;
	}

	match request.action {
		Action::Click | Action::Focus => {
			// 押せる要素へのフォーカスだけの操作は、押下と区別できないので行わない。
			let pressable =
				(host.engine.semantics().iter()).any(|node| node.id == id && node.pressable);

			if request.action == Action::Click || !pressable {
				host.engine.accessibility_activate(id);
			}
		}
		Action::Increment => {
			host.engine.accessibility_adjust(id, true);
		}
		Action::Decrement => {
			host.engine.accessibility_adjust(id, false);
		}
		Action::Expand | Action::Collapse => {
			host.engine
				.accessibility_expand(id, request.action == Action::Expand);
		}
		Action::SetValue => {
			let Some(ActionData::Value(text)) = &request.data else {
				return;
			};

			host.engine.accessibility_activate(id);

			if host.engine.focused_input() == Some(id) {
				host.engine.edit(EditCommand::SelectAll);
				host.engine.replace_text(None, text);
			}
		}
		Action::CustomAction => {
			let Some(ActionData::CustomAction(index)) = request.data else {
				return;
			};
			let nodes = host.engine.semantics();
			let node = nodes.iter().find(|node| node.id == id);
			let action = node.and_then(|node| node.state.actions.get(usize::try_from(index).ok()?));

			if let Some(action) = action {
				host.engine.accessibility_action(id, &action.name);
			}
		}
		_ => {}
	}
}

/// フォーカスのある要素を返す。なければウィンドウ全体を返す。
fn focus(snapshot: &Snapshot) -> NodeId {
	(snapshot.nodes.iter())
		.find(|node| node.focused)
		.map_or(ROOT, |node| NodeId(node.id))
}

/// 前と同じことを表す更新を作る。
pub fn unchanged(snapshot: &Snapshot) -> TreeUpdate {
	TreeUpdate {
		nodes: Vec::new(),
		tree: None,
		tree_id: TreeId::ROOT,
		focus: focus(snapshot),
	}
}

/// 画面全体の木を作る。説明は、アプリの要素より前に読み上げる。
pub fn tree(snapshot: &Snapshot) -> TreeUpdate {
	let mut root = Node::new(NativeRole::Window);
	let mut nodes = Vec::with_capacity(snapshot.nodes.len() + 2);

	if let Some(message) = &snapshot.status {
		let mut node = Node::new(NativeRole::Status);

		node.set_label(message.as_str());
		node.set_live(NativeLive::Polite);
		nodes.push((STATUS, node));
	}

	nodes.extend((snapshot.nodes.iter()).map(|node| (NodeId(node.id), element(node))));

	let children: Vec<_> = nodes.iter().map(|(id, _)| *id).collect();

	root.set_label(snapshot.title.as_str());
	root.set_children(children);
	// Engine の座標は論理ピクセルなので、物理ピクセルへの倍率を付ける。
	root.set_transform(Affine::scale(snapshot.scale));
	nodes.push((ROOT, root));

	TreeUpdate {
		nodes,
		tree: Some(TreeInfo::new(ROOT)),
		tree_id: TreeId::ROOT,
		focus: focus(snapshot),
	}
}

/// 要素を1つ直す。
fn element(node: &SemanticsNode) -> Node {
	let mut native = Node::new(role(node));
	let bounds = node.bounds;

	native.set_bounds(Rect::new(
		bounds.x.into(),
		bounds.y.into(),
		bounds.right().into(),
		bounds.bottom().into(),
	));

	// AccessKit は、文字だけの要素の内容を値として読む。
	if node.role == Role::Text {
		native.set_value(node.label.as_str());
	} else {
		native.set_label(node.label.as_str());

		if let Some(value) = &node.value {
			native.set_value(value.as_str());
		}
	}

	if node.disabled {
		native.set_disabled();
	} else {
		add_actions(&mut native, node);
	}

	set_state(&mut native, node);
	native
}

/// 支援技術から行える操作を付ける。
fn add_actions(native: &mut Node, node: &SemanticsNode) {
	if node.pressable {
		native.add_action(Action::Click);

		// 今の状態から変わる向きの操作だけを見せる。
		match node.state.expanded {
			Some(true) => native.add_action(Action::Collapse),
			Some(false) => native.add_action(Action::Expand),
			None => {}
		}
	}

	match node.role {
		Role::TextInput => {
			native.add_action(Action::Focus);
			native.add_action(Action::SetValue);
		}
		Role::Slider | Role::SpinButton => native.add_action(Action::Focus),
		_ => {}
	}

	if node.state.adjustable {
		native.add_action(Action::Increment);
		native.add_action(Action::Decrement);
	}

	if !node.state.actions.is_empty() {
		let actions = (0..).zip(&node.state.actions);

		// 番号は一覧の中の位置。選ばれたときに名前へ戻す。
		native.add_action(Action::CustomAction);
		native.set_custom_actions(
			actions
				.map(|(id, action)| CustomAction {
					id,
					description: action.label.as_str().into(),
				})
				.collect::<Vec<_>>(),
		);
	}
}

/// 役割に加えて伝える状態を付ける。
fn set_state(native: &mut Node, node: &SemanticsNode) {
	let state = &node.state;

	if let Some(checked) = state.checked {
		native.set_toggled(match checked {
			Checked::False => Toggled::False,
			Checked::True => Toggled::True,
			Checked::Mixed => Toggled::Mixed,
		});
	}

	if let Some(selected) = state.selected {
		native.set_selected(selected);
	}

	if let Some(expanded) = state.expanded {
		native.set_expanded(expanded);
	}

	if let Some(level) = state.level {
		// 一覧の行の深さを、AccessKit は0から数え、OS には1を足して伝える。
		let base = u8::from(node.role == Role::TreeItem);

		native.set_level(level.saturating_sub(base).into());
	}

	if let Some(range) = state.range {
		native.set_min_numeric_value(range.min.into());
		native.set_max_numeric_value(range.max.into());

		if let Some(now) = range.now {
			native.set_numeric_value(now.into());
		}
	}

	if let Some(description) = &state.description {
		native.set_description(description.as_str());
	}

	if state.busy {
		native.set_busy();
	}

	if let Some(identifier) = &state.identifier {
		native.set_author_id(identifier.as_str());
	}

	if let Some(language) = &state.language {
		native.set_language(language.as_str());
	}

	match state.live {
		Live::Off => {}
		Live::Polite => native.set_live(NativeLive::Polite),
		Live::Assertive => native.set_live(NativeLive::Assertive),
	}
}

/// 役割を直す。
fn role(node: &SemanticsNode) -> NativeRole {
	match node.role {
		Role::Button => NativeRole::Button,
		Role::TextInput if node.state.multiline => NativeRole::MultilineTextInput,
		Role::TextInput => NativeRole::TextInput,
		Role::Text => NativeRole::Label,
		Role::Image => NativeRole::Image,
		Role::Link => NativeRole::Link,
		Role::Heading => NativeRole::Heading,
		Role::Checkbox => NativeRole::CheckBox,
		Role::Radio => NativeRole::RadioButton,
		Role::Switch => NativeRole::Switch,
		Role::Tab => NativeRole::Tab,
		Role::Slider => NativeRole::Slider,
		Role::ProgressBar => NativeRole::ProgressIndicator,
		Role::Dialog => NativeRole::Dialog,
		Role::TabList => NativeRole::TabList,
		Role::RadioGroup => NativeRole::RadioGroup,
		Role::List => NativeRole::List,
		Role::ListItem => NativeRole::ListItem,
		Role::Menu => NativeRole::Menu,
		Role::ToolBar => NativeRole::Toolbar,
		Role::Search => NativeRole::Search,
		Role::MenuItem => NativeRole::MenuItem,
		Role::ComboBox => NativeRole::ComboBox,
		Role::SpinButton => NativeRole::SpinButton,
		Role::Tree => NativeRole::Tree,
		Role::TreeItem => NativeRole::TreeItem,
		Role::Group => NativeRole::Group,
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::SemanticsState;

	/// 階層のある一覧の行は、深さ、開閉、選択と、変えられる向きの操作を伝える。
	#[test]
	fn tree_items_carry_their_place_and_state() {
		let native = element(&SemanticsNode {
			id: 1,
			role: Role::TreeItem,
			label: "src".into(),
			value: None,
			bounds: Default::default(),
			focused: false,
			disabled: false,
			pressable: true,
			state: SemanticsState {
				level: Some(2),
				expanded: Some(false),
				selected: Some(true),
				..Default::default()
			},
		});

		assert_eq!(native.role(), NativeRole::TreeItem);
		// AccessKit は0から数える。
		assert_eq!(native.level(), Some(1));
		assert_eq!(native.is_expanded(), Some(false));
		assert_eq!(native.is_selected(), Some(true));
		assert!(native.supports_action(Action::Expand));
		assert!(!native.supports_action(Action::Collapse));
	}
}
