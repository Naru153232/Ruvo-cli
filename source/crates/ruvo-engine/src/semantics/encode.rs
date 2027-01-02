//! 読み上げの一覧を、WebとAndroidのホストへ渡すJSONにする。

use ruvo_platform::{Checked, Live, Role, SemanticsNode};
use serde::Serializer;

/// Web と Android の支援技術へ渡す、プラットフォーム非依存の表示内容。
/// JS の数値で 64 ビット ID が丸められることを避けるため、ID だけは十進文字列にする。
/// 状態は、その状態を持つ要素だけに含める。
#[derive(serde::Serialize)]
struct AccessibleElement<'a> {
	#[serde(serialize_with = "write_id")]
	id: u64,
	role: &'static str,
	label: &'a str,
	value: Option<&'a str>,
	bounds: [f32; 4],
	focused: bool,
	disabled: bool,
	pressable: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	checked: Option<&'static str>,
	#[serde(skip_serializing_if = "Option::is_none")]
	selected: Option<bool>,
	#[serde(skip_serializing_if = "Option::is_none")]
	expanded: Option<bool>,
	#[serde(skip_serializing_if = "Option::is_none")]
	level: Option<u8>,
	#[serde(skip_serializing_if = "Option::is_none")]
	range: Option<Range>,
	#[serde(skip_serializing_if = "Option::is_none")]
	description: Option<&'a str>,
	#[serde(skip_serializing_if = "Option::is_none")]
	live: Option<&'static str>,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	multiline: bool,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	busy: bool,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	adjustable: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	identifier: Option<&'a str>,
	#[serde(skip_serializing_if = "Option::is_none")]
	language: Option<&'a str>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	actions: Vec<Action<'a>>,
}

/// アプリが用意した操作。
#[derive(serde::Serialize)]
struct Action<'a> {
	name: &'a str,
	label: &'a str,
}

/// スライダーと進み具合の値。
#[derive(serde::Serialize)]
struct Range {
	min: f32,
	max: f32,
	now: Option<f32>,
}

/// 10進の文字列として直接出力し、要素ごとに一時的な String を作らない。
fn write_id<S: Serializer>(id: &u64, writer: S) -> Result<S::Ok, S::Error> {
	writer.collect_str(id)
}

/// パスワードなど、共通の読み上げ一覧に存在しない情報は外へ出さない。
pub fn encode_semantics(nodes: &[SemanticsNode]) -> serde_json::Result<String> {
	// 通常の短いラベルと座標を含む1件分を見込み、長い一覧の拡張と複製を抑える。
	let mut output = Vec::with_capacity(nodes.len() * 160 + 2);
	let mut writer = serde_json::Serializer::new(&mut output);

	writer.collect_seq(nodes.iter().map(element))?;
	Ok(String::from_utf8(output).expect("serde_json の出力は UTF-8"))
}

/// 1つの要素を渡す形にする。
fn element(node: &SemanticsNode) -> AccessibleElement<'_> {
	let (rect, state) = (node.bounds, &node.state);

	AccessibleElement {
		id: node.id,
		role: role_name(node.role),
		label: &node.label,
		value: node.value.as_deref(),
		bounds: [rect.x, rect.y, rect.width, rect.height],
		focused: node.focused,
		disabled: node.disabled,
		pressable: node.pressable,
		checked: state.checked.map(|checked| match checked {
			Checked::False => "false",
			Checked::True => "true",
			Checked::Mixed => "mixed",
		}),
		selected: state.selected,
		expanded: state.expanded,
		level: state.level,
		range: state.range.map(|range| Range {
			min: range.min,
			max: range.max,
			now: range.now,
		}),
		description: state.description.as_deref(),
		live: match state.live {
			Live::Off => None,
			Live::Polite => Some("polite"),
			Live::Assertive => Some("assertive"),
		},
		multiline: state.multiline,
		busy: state.busy,
		adjustable: state.adjustable,
		identifier: state.identifier.as_deref(),
		language: state.language.as_deref(),
		actions: (state.actions.iter())
			.map(|action| Action {
				name: &action.name,
				label: &action.label,
			})
			.collect(),
	}
}

/// WAI-ARIAでの役割の名前を返す。
fn role_name(role: Role) -> &'static str {
	match role {
		Role::Button => "button",
		Role::TextInput => "textbox",
		Role::Text => "text",
		Role::Image => "img",
		Role::Link => "link",
		Role::Heading => "heading",
		Role::Checkbox => "checkbox",
		Role::Radio => "radio",
		Role::Switch => "switch",
		Role::Tab => "tab",
		Role::Slider => "slider",
		Role::ProgressBar => "progressbar",
		Role::Dialog => "dialog",
		Role::TabList => "tablist",
		Role::RadioGroup => "radiogroup",
		Role::List => "list",
		Role::ListItem => "listitem",
		Role::Menu => "menu",
		Role::ToolBar => "toolbar",
		Role::Search => "search",
		Role::MenuItem => "menuitem",
		Role::ComboBox => "combobox",
		Role::SpinButton => "spinbutton",
		Role::Tree => "tree",
		Role::TreeItem => "treeitem",
		Role::Group => "group",
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// JS の安全な整数の範囲を超えても ID とラベルを失わない。
	#[test]
	fn preserves_identity_and_unicode() {
		let node = SemanticsNode {
			id: u64::MAX,
			role: Role::Button,
			label: "増やす <＋>".into(),
			value: None,
			bounds: Default::default(),
			focused: true,
			disabled: false,
			pressable: true,
			state: Default::default(),
		};
		let data: serde_json::Value =
			serde_json::from_str(&encode_semantics(&[node]).unwrap()).unwrap();

		assert_eq!(data[0]["id"], u64::MAX.to_string());
		assert_eq!(data[0]["role"], "button");
		assert_eq!(data[0]["label"], "増やす <＋>");
		assert!(data[0]["value"].is_null());
	}
}
