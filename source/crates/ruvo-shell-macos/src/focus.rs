//! 支援技術に知らせるフォーカスの移動を調べる。
//!
//! 主な機能
//! - 前回と今回の読み上げ情報の比較

use ruvo_platform::{NodeId, SemanticsNode};

/// フォーカスのある要素を返す。
pub fn focused(nodes: &[SemanticsNode]) -> Option<NodeId> {
	nodes.iter().find(|node| node.focused).map(|node| node.id)
}

/// フォーカスが移っていれば、移った先を返す。`Some(None)` は、どの要素にもなくなったことを表す。
pub fn moved(before: &[SemanticsNode], after: &[SemanticsNode]) -> Option<Option<NodeId>> {
	let now = focused(after);

	(focused(before) != now).then_some(now)
}
