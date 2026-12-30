//! Gridの計算済みの値。

use std::rc::Rc;

use super::value::Length;

/// 1つの方向に作る列や行、線の番号の上限。壊れた値でメモリを使い切らないようにする。
pub const MAX_TRACKS: usize = 10_000;

/// 1つの一覧で覚える線の名前の上限。
pub const MAX_NAMES: usize = 10_000;

/// 名前と、その線の番号。番号は0から数える。
pub type LineName = (usize, Rc<str>);

/// 列か行の大きさの、片方の端。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Breadth {
	Fixed(Length),
	MinContent,
	MaxContent,
	Auto,
	/// 余りを分ける比(`fr`)。最大の側にだけ現れる。
	Flex(f32),
}

/// 1つの列か行の大きさの範囲。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackSize {
	pub min: Breadth,
	pub max: Breadth,
	/// `fit-content()` の上限。
	pub limit: Option<Length>,
}

/// `grid-template-columns` か `grid-template-rows`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackList {
	pub tracks: Vec<TrackSize>,
	/// 線の名前。`repeat` の分を除いた番号で、小さい順に並べる。
	pub names: Vec<LineName>,
	pub repeat: Option<AutoRepeat>,
	/// 親の列か行を使う(`subgrid`)なら、足す線の名前。
	pub subgrid: Option<SubgridNames>,
}

/// `subgrid` の後に書いた、線ごとの名前。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SubgridNames {
	/// `repeat` の分を除いた、線の順の名前。
	pub lines: Vec<Vec<Rc<str>>>,
	/// `auto-fill` で繰り返す名前と、`lines` の中の挿入する位置。
	pub repeat: Option<(usize, Vec<Vec<Rc<str>>>)>,
}

impl SubgridNames {
	/// 列か行が `count` 個のときの、線の番号の付いた名前を返す。余った名前は使わない。
	pub fn names(&self, count: usize) -> Vec<LineName> {
		let (at, each) = match &self.repeat {
			Some((at, each)) => (*at, &each[..]),
			None => (self.lines.len(), &[][..]),
		};
		let room = (count + 1).saturating_sub(self.lines.len());
		let times = room.checked_div(each.len()).unwrap_or(0);
		let (before, after) = self.lines.split_at(at);
		let repeated = (0..times).flat_map(|_| each);
		let lines = before.iter().chain(repeated).chain(after);

		(lines.take(count + 1).enumerate())
			.flat_map(|(line, names)| names.iter().map(move |name| (line, name.clone())))
			.take(MAX_NAMES)
			.collect()
	}
}

/// 入るだけ繰り返す列か行。
#[derive(Debug, Clone, PartialEq)]
pub struct AutoRepeat {
	/// `TrackList::tracks` の中の、挿入する位置。
	pub at: usize,
	/// `TrackList::names` のうち、挿入する位置より前に書かれた数。
	pub names_before: usize,
	pub tracks: Vec<TrackSize>,
	/// 1回分の中の線の名前。
	pub names: Vec<LineName>,
	/// 子のない列や行を消す(`auto-fit`)か。
	pub fit: bool,
}

/// `grid-template-areas`。どの組も、列、行の順に並べる。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Areas {
	/// 名前と、始まりと終わりの線の番号。番号は0から数える。
	pub named: Vec<(Rc<str>, [[usize; 2]; 2])>,
	/// 列と行の数。
	pub size: [usize; 2],
}

/// Gridにする要素の指定。
#[derive(Debug, Clone, PartialEq)]
pub struct GridStyle {
	pub columns: TrackList,
	pub rows: TrackList,
	pub areas: Areas,
	/// 足りないときに増やす列と行。空にはならない。
	pub auto_columns: Vec<TrackSize>,
	pub auto_rows: Vec<TrackSize>,
	/// 縦に並べてから次の列に進むか。
	pub column_flow: bool,
	/// 前の空きを埋めるか。
	pub dense: bool,
}

/// 子を置く範囲の、片方の端。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GridLine {
	#[default]
	Auto,
	/// 1から数える線の番号。負の番号は終わりから数える。
	Line(i32),
	Span(u16),
	/// 領域の名前。その名前の領域がなければ、同じ名前の最初の線。
	Area(Rc<str>),
	/// 同じ名前の線の中で数えた番号。負の番号は終わりから数える。
	Named(Rc<str>, i32),
	/// 反対側の線から数えて、同じ名前の線がこの数だけ現れるところまで。
	NamedSpan(Rc<str>, u16),
}

impl TrackSize {
	pub const AUTO: Self = Self::same(Breadth::Auto);

	/// 最小と最大が同じ範囲を作る。
	pub const fn same(size: Breadth) -> Self {
		Self {
			min: size,
			max: size,
			limit: None,
		}
	}

	/// 中身を見なくても大きさの目安が決まるかを返す。
	pub fn is_fixed(&self) -> bool {
		matches!(self.min, Breadth::Fixed(_)) || matches!(self.max, Breadth::Fixed(_))
	}
}

impl Default for GridStyle {
	/// 列も行も指定しないGridを返す。
	fn default() -> Self {
		Self {
			columns: TrackList::default(),
			rows: TrackList::default(),
			areas: Areas::default(),
			auto_columns: vec![TrackSize::AUTO],
			auto_rows: vec![TrackSize::AUTO],
			column_flow: false,
			dense: false,
		}
	}
}
