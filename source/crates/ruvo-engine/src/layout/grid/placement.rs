//! Gridの子を置く列と行を決める。大きさは扱わない。

use std::collections::HashMap;

/// 1つの方向で、子がまたがる数の合計の上限。壊れた値でメモリと時間を使い切らないようにする。
const MAX_SPANS: usize = 1_000_000;

/// 1つの方向で占める範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
	pub start: usize,
	pub len: usize,
}

/// 子ごとの範囲と、必要な列と行の数。どの組も、列、行の順に並べる。
pub struct Placement {
	pub areas: Vec<[Span; 2]>,
	pub counts: [usize; 2],
	/// 指定された範囲より前に増えた数。
	pub before: [usize; 2],
}

/// 空きを探すときの進み方。
#[derive(Clone, Copy)]
pub struct Flow {
	/// 縦に並べてから次の列に進むか。
	pub column: bool,
	/// 毎回、最初の空きから探すか。
	pub dense: bool,
}

/// 名前と負の番号を解いた、子の範囲の片方の端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
	Auto,
	/// 指定された範囲の最初の線を0とする番号。
	Line(i32),
	Span(usize),
}

/// 線の番号を解いた範囲。`start` は、指定された範囲の最初の線を0とする。
#[derive(Clone, Copy)]
struct Request {
	start: Option<i32>,
	len: usize,
}

/// 使用済みのます。`major` は、並べ終わったときに進む方向の番号。
struct Occupancy {
	/// 並べる方向のますの数。
	width: usize,
	/// 番号ごとの、使用済みの範囲。始まりと終わりの組を、重ならないように小さい順に並べる。
	lines: Vec<Vec<(usize, usize)>>,
	/// これより前は、すべて埋まっている。
	full: usize,
}

impl Span {
	/// 次の番号を返す。
	pub fn end(self) -> usize {
		self.start + self.len
	}
}

impl Placement {
	/// 数を増やせない方向で、はみ出した子を最後の `count` 番目までに収める。
	pub fn confine(&mut self, axis: usize, count: usize) {
		for area in &mut self.areas {
			let span = &mut area[axis];

			span.start = span.start.min(count.saturating_sub(1));
			span.len = span.len.min(count - span.start);
		}

		self.counts[axis] = count;
		self.before[axis] = 0;
	}
}

/// 数を増やせない方向で、線の番号を `count` 個の列か行の範囲に収める。
pub fn clamp_edges(edges: [Edge; 2], count: usize) -> [Edge; 2] {
	let last = count as i32;
	let len = |edge: Edge| match edge {
		Edge::Span(len) => len.min(count) as i32,
		_ => 1,
	};
	let (start, end) = match edges {
		[Edge::Line(a), Edge::Line(b)] => (a.min(b), a.max(b)),
		[Edge::Line(start), size] => (start, start.saturating_add(len(size))),
		[size, Edge::Line(end)] => (end.saturating_sub(len(size)), end),
		edges => {
			return edges.map(|edge| match edge {
				Edge::Span(len) => Edge::Span(len.min(count)),
				edge => edge,
			});
		}
	};
	let start = start.clamp(0, last - 1);

	[Edge::Line(start), Edge::Line(end.clamp(start + 1, last))]
}

impl Request {
	/// 始まりと終わりの線から範囲を作る。
	fn new(edges: [Edge; 2]) -> Self {
		let (start, len) = match edges {
			[Edge::Line(a), Edge::Line(b)] => (Some(a.min(b)), a.abs_diff(b).max(1) as usize),
			[Edge::Line(a), Edge::Span(len)] => (Some(a), len),
			[Edge::Line(a), Edge::Auto] => (Some(a), 1),
			[Edge::Span(len), Edge::Line(b)] => (Some(b - len as i32), len),
			[Edge::Auto, Edge::Line(b)] => (Some(b - 1), 1),
			[Edge::Span(len), _] | [Edge::Auto, Edge::Span(len)] => (None, len),
			[Edge::Auto, Edge::Auto] => (None, 1),
		};

		Self { start, len }
	}

	/// 前に増えた数だけずらした、始まりの番号を返す。
	fn shifted(self, before: usize) -> Option<usize> {
		self.start.map(|start| (start + before as i32) as usize)
	}
}

impl Occupancy {
	/// 範囲の中に使用済みのますがあれば、それが途切れる番号を返す。その前から始めても必ず重なる。
	/// まだないますは、空いているとみなす。
	fn blocked(&self, major: Span, minor: Span) -> Option<usize> {
		let mut lines = self.lines.iter().take(major.end()).skip(major.start);

		lines.find_map(|line| {
			let next = line.partition_point(|used| used.1 <= minor.start);
			let used = line.get(next).filter(|used| used.0 < minor.end())?;

			Some(used.1)
		})
	}

	/// 並べる方向のますを、少なくとも `width` まで増やす。
	fn widen(&mut self, width: usize) {
		if width > self.width {
			self.width = width;
			self.full = 0;
		}
	}

	/// 範囲を使用済みにする。
	fn fill(&mut self, major: Span, minor: Span) {
		if self.lines.len() < major.end() {
			self.lines.resize(major.end(), Vec::new());
		}

		for line in &mut self.lines[major.start..major.end()] {
			// 重なるか隣り合う範囲を、1つにまとめる。
			let first = line.partition_point(|used| used.1 < minor.start);
			let last = line.partition_point(|used| used.0 <= minor.end());
			let merged = line[first..last]
				.iter()
				.fold((minor.start, minor.end()), |(start, end), used| {
					(start.min(used.0), end.max(used.1))
				});

			line.splice(first..last, [merged]);
		}

		let whole = (0, self.width);

		while (self.lines.get(self.full)).is_some_and(|line| line.first() == Some(&whole)) {
			self.full += 1;
		}
	}
}

/// 子を1つずつ空いているますに置く。
struct Placer {
	occupied: Occupancy,
	/// 子の順に並べた、`[列, 行]` の範囲。
	areas: Vec<[Span; 2]>,
	/// 並べる方向と、次へ進む方向の番号。0が横、1が縦。
	minor: usize,
	major: usize,
	before: [usize; 2],
	dense: bool,
}

impl Placer {
	/// 位置の決まっている範囲を、前に増えた分だけずらして返す。
	fn fixed(&self, request: &[Request; 2], axis: usize) -> Option<Span> {
		let start = request[axis].shifted(self.before[axis])?;
		let len = request[axis].len;

		Some(Span { start, len })
	}

	/// 子を置き、ますを使用済みにする。
	fn settle(&mut self, index: usize, major: Span, minor: Span) {
		self.occupied.fill(major, minor);
		self.areas[index][self.major] = major;
		self.areas[index][self.minor] = minor;
	}

	/// 両方の位置が決まっている子を置く。
	fn place_fixed(&mut self, requests: &[[Request; 2]]) {
		for (index, request) in requests.iter().enumerate() {
			let major = self.fixed(request, self.major);
			let minor = self.fixed(request, self.minor);

			if let (Some(major), Some(minor)) = (major, minor) {
				self.settle(index, major, minor);
			}
		}
	}

	/// 進む方向の位置だけが決まっている子を、その中の空きに置く。
	fn place_locked(&mut self, requests: &[[Request; 2]]) {
		// `dense` では前にしか空きが減らないので、同じ形の子は前に見つけた場所から探し始めてよい。
		let mut next_in_line = HashMap::new();

		for (index, request) in requests.iter().enumerate() {
			let major = self.fixed(request, self.major);
			let (Some(major), None) = (major, request[self.minor].start) else {
				continue;
			};
			let len = request[self.minor].len;
			let shape = if self.dense { (major.len, len) } else { (0, 0) };
			let next = next_in_line.entry((major.start, shape)).or_insert(0);
			let mut start = *next;

			while let Some(end) = self.occupied.blocked(major, Span { start, len }) {
				start = end;
			}

			*next = start + len;
			// 指定された範囲に空きがなければ、並べる方向を広げる。
			self.occupied.widen(start + len);
			self.settle(index, major, Span { start, len });
		}
	}

	/// 残りの子を、前に置いた子の続きから順に置く。
	fn place_flowing(&mut self, requests: &[[Request; 2]]) {
		let (mut line, mut column) = (0, 0);
		// `dense` では空きが減るだけなので、同じ形の子は前に見つけた場所から探し始めてよい。
		let mut found = HashMap::new();

		for (index, request) in requests.iter().enumerate() {
			if request[self.major].start.is_some() {
				continue;
			}

			let known = request[self.minor].shifted(self.before[self.minor]);
			let (depth, len) = (request[self.major].len, request[self.minor].len);

			if self.dense {
				let last = found.get(&(depth, len, known)).copied();

				(line, column) = last.unwrap_or((0, 0)).max((self.occupied.full, 0));
			}

			if let Some(start) = known {
				line += usize::from(start < column);
				column = start;
			}

			loop {
				let major = Span {
					start: line,
					len: depth,
				};
				let minor = Span { start: column, len };

				let next = match minor.end() > self.occupied.width {
					true => Some(self.occupied.width),
					false => self.occupied.blocked(major, minor),
				};
				let Some(next) = next else {
					self.settle(index, major, minor);
					break;
				};

				if known.is_none() && next + len <= self.occupied.width {
					column = next;
				} else {
					(line, column) = (line + 1, known.unwrap_or(0));
				}
			}

			if self.dense {
				found.insert((depth, len, known), (line, column));
			}
		}
	}
}

/// またがる数の合計が上限を超えるときに、子ごとのまたがる数を等しい上限まで減らす。
fn limit_spans(requests: &mut [[Request; 2]]) {
	for axis in [0, 1] {
		let sum: usize = requests.iter().map(|request| request[axis].len).sum();

		if sum <= MAX_SPANS {
			continue;
		}

		let most = (MAX_SPANS / requests.len()).max(1);

		for request in requests.iter_mut() {
			request[axis].len = request[axis].len.min(most);
		}
	}
}

/// 子の `[列, 行]` の線から、置く範囲を決める。並びは子の順のまま返す。
pub fn place_items(items: &[[[Edge; 2]; 2]], explicit: [usize; 2], flow: Flow) -> Placement {
	let (minor, major) = (usize::from(flow.column), usize::from(!flow.column));
	let mut requests: Vec<[Request; 2]> = (items.iter())
		.map(|edges| edges.map(Request::new))
		.collect();

	limit_spans(&mut requests);
	let before = [0, 1].map(|axis| {
		let first = requests.iter().filter_map(|request| request[axis].start);

		first.min().map_or(0, |first| (-first).max(0) as usize)
	});

	// 並べる方向の数は、指定された範囲と、位置か長さの決まった子がすべて入る大きさにする。
	let ends = requests.iter().map(|request| {
		let start = request[minor].shifted(before[minor]).unwrap_or(0);

		start + request[minor].len
	});
	let width = ends.max().unwrap_or(0).max(before[minor] + explicit[minor]);
	let mut placer = Placer {
		occupied: Occupancy {
			width,
			lines: Vec::new(),
			full: 0,
		},
		areas: vec![[Span::default(); 2]; items.len()],
		minor,
		major,
		before,
		dense: flow.dense,
	};

	placer.place_fixed(&requests);
	placer.place_locked(&requests);
	placer.place_flowing(&requests);

	let mut counts = [0; 2];

	counts[minor] = placer.occupied.width;
	counts[major] = (placer.occupied.lines.len()).max(before[major] + explicit[major]);

	Placement {
		areas: placer.areas,
		counts,
		before,
	}
}
