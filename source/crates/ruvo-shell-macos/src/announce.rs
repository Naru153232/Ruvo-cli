//! フォーカスを移さずに読み上げる内容を決める。
//!
//! 主な機能
//! - `aria-live` などを指定した要素の、内容の変化の検出

use std::collections::HashMap;

use ruvo_platform::{Live, NodeId, Role, SemanticsNode};

/// 読み上げる内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
	pub text: String,
	/// いまの読み上げを止めて伝えるか。
	pub urgent: bool,
}

/// 前回の表示から変わった、自動で読み上げる要素の内容を返す。
///
/// 新しく現れた要素は、急ぎの指定があるものだけを読む。スクロールで見えただけの要素まで
/// 読み上げないためである。最初の表示では何も読まない。入力欄は、打つたびに全文を読まないように除く。
pub fn announcements(before: &[SemanticsNode], after: &[SemanticsNode]) -> Vec<Announcement> {
	if before.is_empty() {
		return Vec::new();
	}

	let old: HashMap<NodeId, &SemanticsNode> = before.iter().map(|node| (node.id, node)).collect();
	let is_new = |node: &SemanticsNode| match old.get(&node.id) {
		Some(old) => old.label != node.label || old.value != node.value,
		None => node.state.live == Live::Assertive,
	};

	after
		.iter()
		.filter(|node| node.state.live != Live::Off && node.role != Role::TextInput)
		.filter(|node| is_new(node))
		.map(|node| Announcement {
			text: describe(node),
			urgent: node.state.live == Live::Assertive,
		})
		.filter(|announcement| !announcement.text.is_empty())
		.collect()
}

/// 名前と値をつなげて、読み上げる文にする。
fn describe(node: &SemanticsNode) -> String {
	let parts = [Some(node.label.as_str()), node.value.as_deref()];
	let parts: Vec<&str> = parts
		.into_iter()
		.flatten()
		.filter(|text| !text.is_empty())
		.collect();

	parts.join("、")
}
