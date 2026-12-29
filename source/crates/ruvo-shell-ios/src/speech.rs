//! 要素の状態を、VoiceOver が読む文に直す。
//!
//! 主な機能
//! - オンとオフ、開閉、割合を表す値
//! - 名前の後に読む補足
//! - 内容が変わったときに知らせる文
//! - 端末の言語に合わせた言葉の選択

use ruvo_platform::{Checked, Live, Role, SemanticsNode, ValueRange};

/// 読み上げに使う言葉。
#[derive(Debug, PartialEq, Eq)]
pub struct Words {
	on: &'static str,
	off: &'static str,
	mixed: &'static str,
	expanded: &'static str,
	collapsed: &'static str,
	busy: &'static str,
	edit: &'static str,
	/// 言葉をつなぐ区切り。
	separator: &'static str,
}

/// 日本語の言葉。
const JAPANESE: Words = Words {
	on: "オン",
	off: "オフ",
	mixed: "一部オン",
	expanded: "展開済み",
	collapsed: "折りたたみ済み",
	busy: "更新中",
	edit: "ダブルタップで編集",
	separator: "、",
};

/// 英語の言葉。日本語以外の端末でも使う。
const ENGLISH: Words = Words {
	on: "On",
	off: "Off",
	mixed: "Mixed",
	expanded: "Expanded",
	collapsed: "Collapsed",
	busy: "Busy",
	edit: "Double tap to edit",
	separator: ", ",
};

/// `ja-JP` のような言語の名前に合う言葉を返す。
pub fn words(language: &str) -> &'static Words {
	let primary = language.split(['-', '_']).next().unwrap_or_default();

	if primary.eq_ignore_ascii_case("ja") {
		&JAPANESE
	} else {
		&ENGLISH
	}
}

/// 名前の次に読む値を返す。伝える状態がなければ `None`。
pub fn value(node: &SemanticsNode, words: &Words) -> Option<String> {
	let state = &node.state;
	let checked = state.checked.filter(|_| !is_choice(node.role));
	let mut parts = Vec::new();

	if let Some(checked) = checked {
		parts.push(match checked {
			Checked::True => words.on.to_owned(),
			Checked::False => words.off.to_owned(),
			Checked::Mixed => words.mixed.to_owned(),
		});
	}

	if let Some(value) = &node.value {
		parts.push(value.clone());
	} else if let Some(value) = state.range.and_then(percent) {
		parts.push(value);
	}

	if let Some(expanded) = state.expanded {
		let text = if expanded {
			words.expanded
		} else {
			words.collapsed
		};

		parts.push(text.to_owned());
	}

	if state.busy {
		parts.push(words.busy.to_owned());
	}

	(!parts.is_empty()).then(|| parts.join(words.separator))
}

/// 値の後に読む補足を返す。
pub fn hint(node: &SemanticsNode, words: &Words) -> Option<String> {
	let mut parts = Vec::new();

	if let Some(description) = &node.state.description {
		parts.push(description.as_str());
	}

	if node.role == Role::TextInput && !node.disabled {
		parts.push(words.edit);
	}

	(!parts.is_empty()).then(|| parts.join(words.separator))
}

/// 「選択中」と読む要素かを返す。
pub fn is_selected(node: &SemanticsNode) -> bool {
	let chosen = is_choice(node.role) && node.state.checked == Some(Checked::True);

	chosen || node.state.selected == Some(true)
}

/// 変化を知らせる文を返す。`before` は同じ要素の前の内容で、現れたばかりなら `None`。
pub fn announcement(
	before: Option<&SemanticsNode>,
	node: &SemanticsNode,
	words: &Words,
) -> Option<String> {
	if node.state.live == Live::Off {
		return None;
	}

	let text = |node: &SemanticsNode| {
		let label = Some(node.label.clone()).filter(|label| !label.is_empty());
		let parts: Vec<_> = label.into_iter().chain(value(node, words)).collect();

		parts.join(words.separator)
	};
	let now = text(node);

	(!now.is_empty() && before.map(text).as_ref() != Some(&now)).then_some(now)
}

/// いくつかの中から1つを選ぶ部品かを返す。
fn is_choice(role: Role) -> bool {
	matches!(role, Role::Radio | Role::Tab)
}

/// 範囲の中の位置を百分率で返す。値が分からなければ `None`。
fn percent(range: ValueRange) -> Option<String> {
	let now = range.now?;
	let width = range.max - range.min;

	if width <= 0.0 {
		return None;
	}

	Some(format!("{}%", ((now - range.min) / width * 100.0).round()))
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::{Rect, SemanticsState};

	/// 状態だけを変えた要素を作る。
	fn node(role: Role, state: SemanticsState) -> SemanticsNode {
		SemanticsNode {
			id: 1,
			role,
			label: "名前".into(),
			value: None,
			bounds: Rect::default(),
			focused: false,
			disabled: false,
			pressable: true,
			state,
		}
	}

	/// チェックは値で、択一の部品は「選択中」で伝え、二重に読まない。
	#[test]
	fn separates_checked_and_selected() {
		let state = |checked| SemanticsState {
			checked: Some(checked),
			..Default::default()
		};
		let checkbox = node(Role::Checkbox, state(Checked::Mixed));
		let radio = node(Role::Radio, state(Checked::True));

		assert_eq!(value(&checkbox, &JAPANESE).as_deref(), Some("一部オン"));
		assert!(!is_selected(&checkbox));
		assert_eq!(value(&radio, &JAPANESE), None);
		assert!(is_selected(&radio));
		assert!(!is_selected(&node(Role::Radio, state(Checked::False))));
	}

	/// 割合は範囲の下限から数え、文の指定があればそれを優先する。
	#[test]
	fn describes_ranges() {
		let range = |min, max, now| SemanticsState {
			range: Some(ValueRange { min, max, now }),
			..Default::default()
		};
		let mut slider = node(Role::Slider, range(10.0, 20.0, Some(15.0)));

		assert_eq!(value(&slider, &JAPANESE).as_deref(), Some("50%"));
		slider.value = Some("中くらい".into());
		assert_eq!(value(&slider, &JAPANESE).as_deref(), Some("中くらい"));
		assert_eq!(
			value(&node(Role::ProgressBar, range(0.0, 1.0, None)), &JAPANESE),
			None
		);
		assert_eq!(
			value(&node(Role::Slider, range(1.0, 1.0, Some(1.0))), &JAPANESE),
			None
		);
	}

	/// 開閉と補足を、値と使い方の案内に加える。
	#[test]
	fn adds_expansion_and_description() {
		let state = SemanticsState {
			expanded: Some(false),
			description: Some("半角で入力".into()),
			..Default::default()
		};
		let mut input = node(Role::TextInput, state);

		assert_eq!(value(&input, &JAPANESE).as_deref(), Some("折りたたみ済み"));
		assert_eq!(
			hint(&input, &JAPANESE).as_deref(),
			Some("半角で入力、ダブルタップで編集")
		);
		input.disabled = true;
		assert_eq!(hint(&input, &JAPANESE).as_deref(), Some("半角で入力"));
		assert_eq!(hint(&node(Role::Text, Default::default()), &JAPANESE), None);
	}

	/// 知らせる指定のある要素だけを、内容が変わったときに一度読む。
	#[test]
	fn announces_only_live_changes() {
		let live = SemanticsState {
			live: Live::Polite,
			..Default::default()
		};
		let before = node(Role::Text, live.clone());
		let mut after = before.clone();

		after.bounds.y = 10.0;
		assert_eq!(announcement(Some(&before), &after, &JAPANESE), None);
		after.label = "保存しました".into();
		assert_eq!(
			announcement(Some(&before), &after, &JAPANESE).as_deref(),
			Some("保存しました")
		);
		assert_eq!(
			announcement(None, &after, &JAPANESE).as_deref(),
			Some("保存しました")
		);
		after.state.live = Live::Off;
		assert_eq!(announcement(Some(&before), &after, &JAPANESE), None);
	}

	/// 日本語の端末では日本語、それ以外では英語で読む。
	#[test]
	fn follows_device_language() {
		let state = SemanticsState {
			checked: Some(Checked::True),
			expanded: Some(true),
			..Default::default()
		};
		let switch = node(Role::Switch, state);
		let input = node(Role::TextInput, Default::default());

		assert_eq!(words("ja-JP"), &JAPANESE);
		assert_eq!(words("ja"), &JAPANESE);
		assert_eq!(words("jam"), &ENGLISH);
		assert_eq!(words(""), &ENGLISH);
		assert_eq!(
			value(&switch, words("en-US")).as_deref(),
			Some("On, Expanded")
		);
		assert_eq!(
			hint(&input, words("fr-FR")).as_deref(),
			Some("Double tap to edit")
		);
	}
}
