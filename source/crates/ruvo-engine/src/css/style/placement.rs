//! 配置方法、整列、はみ出し方を表す値と、並べる向きに応じた解釈。

use crate::css::value::Length;

/// `container-type`。大きさを調べる向きは、中身の大きさに影響されない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerType {
	Normal,
	/// 幅だけ。
	InlineSize,
	/// 幅と高さ。
	Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
	/// 子を上から順に並べる。余白は相殺しない。
	Block,
	Flex,
	Grid,
	/// 自分の箱を作らず、子を親に直接並べる。
	Contents,
	None,
}

/// 文章を周りに回り込ませて、片側に寄せるか。`inline-start` などは、読むときに左右へ直す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Float {
	None,
	Left,
	Right,
}

/// 前にある、どちら側の浮動要素より下に置くか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clear {
	None,
	Left,
	Right,
	Both,
}

/// 要素が親の中でどう並ぶか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outer {
	/// 1つで1行を使う。
	Block,
	/// 文章の一部になる。`display: inline`。
	Inline,
	/// 大きさを持つ箱のまま行に並ぶ。`inline-block`、`inline-flex`、`inline-grid`。
	InlineBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
	Row,
	RowReverse,
	Column,
	ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
	NoWrap,
	Wrap,
	WrapReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
	/// 書字方向の始まり。並びを逆にしても変わらない。
	Start,
	/// 書字方向の終わり。
	End,
	/// 画面の左。
	Left,
	/// 画面の右。
	Right,
	/// 並びの始まり。逆向きの並びでは反対側になる。
	FlexStart,
	/// 並びの終わり。
	FlexEnd,
	Center,
	Between,
	Around,
	Evenly,
	Stretch,
}

impl Justify {
	/// 並びの始まりを `Start`、終わりを `End` として、寄せる側を表し直す。
	/// `horizontal` は横に並べるか、`reverse` は逆向きに並べるか。
	pub fn along(self, horizontal: bool, reverse: bool, rtl: bool) -> Self {
		let side = match self {
			// 縦の並びでは、左右の指定は `start` と同じになる。
			Self::Left | Self::Right if !horizontal => Self::Start,
			Self::Left if rtl => Self::End,
			Self::Left => Self::Start,
			Self::Right if rtl => Self::Start,
			Self::Right => Self::End,
			other => other,
		};

		match side {
			Self::Start if reverse => Self::End,
			Self::End if reverse => Self::Start,
			Self::FlexStart => Self::Start,
			Self::FlexEnd => Self::End,
			other => other,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
	/// 書字方向の始まり。`wrap-reverse` でも変わらない。
	Start,
	End,
	/// 並びの始まり。`wrap-reverse` では反対側になる。
	FlexStart,
	FlexEnd,
	/// 揃える要素自身の、書字方向の始まり。
	SelfStart,
	SelfEnd,
	/// 画面の左。横の揃え方だけで使う。
	Left,
	/// 画面の右。
	Right,
	Center,
	Stretch,
	Baseline,
}

impl Align {
	/// 横の揃え方の左右を、親の書字方向の始まりか終わりに直す。
	pub fn across(self, rtl: bool) -> Self {
		match self {
			Self::Left if rtl => Self::End,
			Self::Right if rtl => Self::Start,
			Self::Left => Self::Start,
			Self::Right => Self::End,
			other => other,
		}
	}

	/// 並びの始まりを `Start`、終わりを `End` として、寄せる側を表し直す。
	/// `reverse` は逆向きに並べるか、`turned` は揃える要素の書字方向が親と反対か。
	/// 左右は、[`Self::across`] で先に直しておく。
	pub fn along(self, reverse: bool, turned: bool) -> Self {
		let side = match self {
			Self::SelfStart if turned => Self::End,
			Self::SelfEnd if turned => Self::Start,
			Self::SelfStart => Self::Start,
			Self::SelfEnd => Self::End,
			other => other,
		};

		match side {
			Self::Start if reverse => Self::End,
			Self::End if reverse => Self::Start,
			Self::FlexStart => Self::Start,
			Self::FlexEnd => Self::End,
			other => other,
		}
	}
}

/// 行の中での縦の揃え方。`vertical-align`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum VerticalAlign {
	#[default]
	Baseline,
	/// 基線から持ち上げる長さ。割合は行の高さが基準。
	Raise(Length),
	Sub,
	Super,
	Middle,
	TextTop,
	TextBottom,
	/// 行の上端。
	Top,
	/// 行の下端。
	Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
	Static,
	Relative,
	/// 端に達したら、親の中で画面に残る。
	Sticky,
	Absolute,
	Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
	Visible,
	/// 切り抜くだけで、スクロールする要素にはしない。もう一方の軸には影響しない。
	Clip,
	Hidden,
	Scroll,
}

/// `overscroll-behavior`。端に着いた後の余りを、外側の要素に渡すかを決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overscroll {
	Auto,
	/// 外側に渡さない。自分は端より先へ引ける。
	Contain,
	/// 外側に渡さず、自分も端より先へ引かない。
	None,
}
