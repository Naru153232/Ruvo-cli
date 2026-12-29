//! 画面の座標を AppKit の支援技術向けの座標に直す。
//!
//! 主な機能
//! - 上下の基準の変換

/// 左上を原点とする縦の位置を、左下を原点とする位置に直す。返すのは要素の下端の位置。
///
/// 支援技術に渡す親ビュー基準の枠は、ビューの `isFlipped` に関係なく左下を原点とする。
pub fn from_bottom(top: f64, height: f64, view_height: f64) -> f64 {
	view_height - top - height
}
