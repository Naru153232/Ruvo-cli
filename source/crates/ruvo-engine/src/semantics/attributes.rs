//! `role` と `aria-*` 属性から、役割と状態を決める。知らない値は指定がないものとして扱う。

use ruvo_platform::{Checked, Live, Role, SemanticsAction, SemanticsState, ValueRange};
use serde_json::Value;

use crate::tree::{ElementData, Node};

/// 見出しの深さの指定がないときの値。WAI-ARIAに合わせる。
const HEADING_LEVEL: u8 = 2;

/// 要素の役割を返す。中の要素だけを見せる入れ物は `None`。
pub fn role_of(element: &ElementData) -> Option<Role> {
	let native = match &*element.tag {
		"button" => Some(Role::Button),
		// 編集中の文字と結び付くので、ほかの部品に見せかけない。
		"input" | "textarea" => return Some(Role::TextInput),
		// `::before` と `::after` の文字も、文字として読む。
		"text" | "::before" | "::after" => Some(Role::Text),
		"image" => Some(Role::Image),
		// 名前のないアイコンは飾りとみなす。
		"svg" if is_named_svg(element) => Some(Role::Image),
		_ => None,
	};
	let role = match element.text("role") {
		_ if is_decorative(element) => return None,
		Some(name) => named_role(name),
		None => None,
	};
	// 押せる標準の部品を、操作できない役割で隠さない。
	let role = role.filter(|role| native != Some(Role::Button) || is_operable(*role));

	// 名前のない入れ物は、何の画面か分からないので伝えない。
	let role = role.filter(|role| {
		!is_container(*role)
			|| ["aria-label", "aria-labelledby"].iter().any(|name| {
				let label = element.text(name);

				label.is_some_and(|label| !label.is_empty())
			})
	});

	role.or(native)
}

/// 読み上げる名前を持つ `svg` かを返す。
fn is_named_svg(element: &ElementData) -> bool {
	let title = element
		.image
		.as_ref()
		.and_then(|image| image.title.as_ref());

	title.is_some()
		|| element
			.text("aria-label")
			.is_some_and(|label| !label.is_empty())
}

/// 飾りの画像かを返す。文字は飾りと書かれていても読める必要があるので、画像だけに限る。
pub fn is_decorative(element: &ElementData) -> bool {
	matches!(&*element.tag, "image" | "svg")
		&& matches!(element.text("role"), Some("none" | "presentation"))
}

/// `role` 属性の名前を役割にする。
fn named_role(name: &str) -> Option<Role> {
	Some(match name {
		"button" => Role::Button,
		"text" => Role::Text,
		"link" => Role::Link,
		"heading" => Role::Heading,
		"checkbox" => Role::Checkbox,
		"radio" => Role::Radio,
		"switch" => Role::Switch,
		"tab" => Role::Tab,
		"slider" => Role::Slider,
		"progressbar" => Role::ProgressBar,
		"dialog" | "alertdialog" => Role::Dialog,
		"tablist" => Role::TabList,
		"radiogroup" => Role::RadioGroup,
		"list" | "grid" | "table" => Role::List,
		"listitem" | "row" => Role::ListItem,
		"menu" | "menubar" => Role::Menu,
		"toolbar" => Role::ToolBar,
		"search" => Role::Search,
		"menuitem" => Role::MenuItem,
		"combobox" => Role::ComboBox,
		"spinbutton" => Role::SpinButton,
		"tree" => Role::Tree,
		"treeitem" => Role::TreeItem,
		"group" => Role::Group,
		"img" => Role::Image,
		_ => return None,
	})
}

/// 読み上げの一覧での役割を返す。`accessible` は、役割のない要素をまとめて読ませるか、外す。
pub fn shown_role(element: &ElementData) -> Option<Role> {
	match element.props.get("accessible").and_then(Value::as_bool) {
		Some(false) => None,
		Some(true) => role_of(element).or(Some(Role::Group)),
		None => role_of(element),
	}
}

/// 支援技術の操作の名前のうち、押す、増減する、閉じるの操作として扱うもの。
const STANDARD: [&str; 5] = ["activate", "increment", "decrement", "escape", "magicTap"];

/// アプリが `accessibilityActions` に書いた操作を返す。
fn listed_actions(element: &ElementData) -> Vec<SemanticsAction> {
	let Some(text) = element.text("accessibilityActions") else {
		return Vec::new();
	};
	let list: Vec<Value> = serde_json::from_str(text).unwrap_or_default();
	let actions = list.iter().filter_map(|action| {
		let name = action.get("name")?.as_str()?;
		let label = action.get("label").and_then(Value::as_str).unwrap_or(name);

		Some(SemanticsAction {
			name: name.to_owned(),
			label: label.to_owned(),
		})
	});

	actions.collect()
}

/// アプリがその名前の操作を用意しているかを返す。
pub fn has_action(element: &ElementData, name: &str) -> bool {
	(listed_actions(element).iter()).any(|action| action.name == name)
}

/// 押すとクリックになる役割かを返す。
pub fn is_pressable(role: Role) -> bool {
	matches!(
		role,
		Role::Button
			| Role::Link
			| Role::Checkbox
			| Role::Radio
			| Role::Switch
			| Role::Tab
			| Role::MenuItem
			| Role::ComboBox
			| Role::TreeItem
	)
}

/// フォーカスを受け取って操作できる役割かを返す。
pub fn is_operable(role: Role) -> bool {
	is_pressable(role) || matches!(role, Role::TextInput | Role::Slider | Role::SpinButton)
}

/// 中の要素を別々に読む入れ物の役割かを返す。
pub fn is_container(role: Role) -> bool {
	matches!(
		role,
		Role::Dialog
			| Role::TabList
			| Role::RadioGroup
			| Role::List
			| Role::ListItem
			| Role::Menu
			| Role::ToolBar
			| Role::Search
			| Role::Tree
	)
}

/// 中に操作できる部品を置ける役割かを返す。ほかの役割では、中の要素は見た目だけになる。
pub fn may_contain_controls(role: Role) -> bool {
	matches!(role, Role::Heading | Role::Link | Role::Text)
}

/// ノードが条件に合う役割を持つかを返す。文字列は役割を持たない。
pub fn has_role(node: &Node, matches: fn(Role) -> bool) -> bool {
	node.element().and_then(role_of).is_some_and(matches)
}

/// 属性から状態を読む。
pub fn state_of(element: &ElementData, role: Role, live: Live) -> SemanticsState {
	let flag = |name: &str| given(element, name).map(|_| element.flag(name));
	let (standard, actions): (Vec<_>, Vec<_>) =
		(listed_actions(element).into_iter()).partition(|action| STANDARD.contains(&&*action.name));
	let steps = |action: &SemanticsAction| matches!(&*action.name, "increment" | "decrement");

	SemanticsState {
		checked: checked(element, role),
		selected: flag("aria-selected").or((role == Role::Tab).then_some(false)),
		expanded: flag("aria-expanded"),
		level: match role {
			Role::Heading => Some(level(element, HEADING_LEVEL)),
			Role::TreeItem => Some(level(element, 1)),
			_ => None,
		},
		range: matches!(role, Role::Slider | Role::ProgressBar | Role::SpinButton)
			.then(|| range(element))
			.flatten(),
		description: element.text("aria-description").map(str::to_owned),
		live,
		multiline: &*element.tag == "textarea",
		busy: element.flag("aria-busy"),
		adjustable: matches!(role, Role::Slider | Role::SpinButton) || standard.iter().any(steps),
		identifier: (element.text("testID").or(element.text("id"))).map(str::to_owned),
		// 外側の指定も効くので、呼び出し側が入れる。
		language: None,
		actions,
	}
}

/// 要素が自動の読み上げを指定していれば返す。
pub fn live_of(element: &ElementData) -> Option<Live> {
	match (element.text("aria-live"), element.text("role")) {
		(Some("off"), _) => Some(Live::Off),
		(Some("polite"), _) | (None, Some("status")) => Some(Live::Polite),
		(Some("assertive"), _) | (None, Some("alert")) => Some(Live::Assertive),
		_ => None,
	}
}

/// 属性の値を返す。
fn given<'a>(element: &'a ElementData, name: &str) -> Option<&'a Value> {
	element.props.get(name)
}

/// オンとオフの状態を読む。選択する部品では、指定がなければオフになる。
fn checked(element: &ElementData, role: Role) -> Option<Checked> {
	let name = match role {
		Role::Checkbox | Role::Radio | Role::Switch => ["aria-checked", "checked"]
			.into_iter()
			.find(|name| given(element, name).is_some())
			.unwrap_or("aria-checked"),
		Role::Button => {
			given(element, "aria-pressed")?;
			"aria-pressed"
		}
		_ => return None,
	};

	Some(match element.text(name) {
		Some("mixed") => Checked::Mixed,
		_ if element.flag(name) => Checked::True,
		_ => Checked::False,
	})
}

/// 数、または数を表す文字列を読む。
fn number(element: &ElementData, name: &str) -> Option<f32> {
	let number = match given(element, name)? {
		Value::Number(value) => value.as_f64()? as f32,
		Value::String(value) => value.trim().parse().ok()?,
		_ => return None,
	};

	number.is_finite().then_some(number)
}

/// 見出しや階層のある一覧の行の、深さを読む。
fn level(element: &ElementData, default: u8) -> u8 {
	number(element, "aria-level")
		.filter(|level| (1.0..=255.0).contains(level))
		.map_or(default, |level| level as u8)
}

/// 値の範囲を読む。上限が下限より小さければ伝えない。
fn range(element: &ElementData) -> Option<ValueRange> {
	let min = number(element, "aria-valuemin").unwrap_or(0.0);
	let max = number(element, "aria-valuemax").unwrap_or(100.0);

	(min <= max).then(|| ValueRange {
		min,
		max,
		now: number(element, "aria-valuenow").map(|now| now.clamp(min, max)),
	})
}
