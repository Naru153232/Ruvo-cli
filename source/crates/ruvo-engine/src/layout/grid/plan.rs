//! 書かれた列と行を展開し、子を置く場所と、決まった列と行の位置をまとめる。

use std::ops::Range;
use std::rc::Rc;

use super::names::{LineMap, resolve};
use super::placement::{Edge, Flow, Placement, Span, clamp_edges, place_items};
use super::subgrid::Inherited;
use super::tracks::{Track, total};
use crate::css::grid::{
	AutoRepeat, Breadth, GridLine, GridStyle, LineName, MAX_NAMES, MAX_TRACKS, TrackList, TrackSize,
};
use crate::css::style::{Justify, LayoutStyle};
use crate::css::value::Length;
use crate::layout::flex::distribute;

/// 列か行の全体の範囲。`auto-fill` の回数を決めるのに使う。
#[derive(Clone, Copy)]
pub struct Room {
	pub size: Option<f32>,
	pub min: f32,
	pub max: f32,
}

/// 繰り返しを展開した列か行。
struct Expanded {
	tracks: Vec<TrackSize>,
	names: Vec<LineName>,
	/// `auto-fit` で増やした範囲。
	fit: Range<usize>,
}

/// 大きさを決めるために集めた、Gridの指定と置いた子。
pub struct Plan {
	style: Rc<GridStyle>,
	pub placement: Placement,
	/// 書かれた列と行を、繰り返しを含めて並べたもの。
	explicit: [Vec<TrackSize>; 2],
	/// `auto-fit` で増やした範囲。
	fit: [Range<usize>; 2],
	/// 名前の付いた線。
	maps: [LineMap; 2],
}

/// 位置まで決まった列か行。
pub struct Positions(Vec<(f32, f32)>);

impl Room {
	/// 大きさが決まっている範囲を作る。
	pub fn definite(size: f32) -> Self {
		Self {
			size: Some(size),
			min: size,
			max: size,
		}
	}
}

impl Positions {
	/// 余りを配って、それぞれの始まりと終わりを決める。
	pub fn new(tracks: &[Track], gap: f32, justify: Justify, size: f32) -> Self {
		let visible = tracks.iter().filter(|track| !track.collapsed).count();
		let free = size - total(tracks, gap);
		let (mut at, spacing) = match visible {
			0 => (0.0, 0.0),
			count => distribute(justify, free, count),
		};
		let mut left = visible;
		let positions = tracks.iter().map(|track| {
			let start = at;

			at += track.base;
			let end = at;

			if !track.collapsed {
				left -= 1;

				if left > 0 {
					at += gap + spacing;
				}
			}

			(start, end)
		});

		Self(positions.collect())
	}

	/// 決まっている始まりと終わりから作る。
	pub fn from_lines(lines: Vec<(f32, f32)>) -> Self {
		Self(lines)
	}

	/// 範囲の中のそれぞれの位置を、範囲の端から測って返す。`flipped` なら終わりから数える。
	pub fn within(&self, span: Span, flipped: bool) -> Vec<(f32, f32)> {
		let (from, size) = self.area(span);
		let own = self.0[span.start..span.end()].iter();
		let lines = own.map(|(start, end)| (start - from, end - from));

		match flipped {
			true => (lines.rev())
				.map(|(start, end)| (size - end, size - start))
				.collect(),
			false => lines.collect(),
		}
	}

	/// 最後の列か行の終わりを返す。
	pub fn end(&self) -> f32 {
		self.0.last().map_or(0.0, |(_, end)| *end)
	}

	/// 範囲の始まりと大きさを返す。
	pub fn area(&self, span: Span) -> (f32, f32) {
		let start = self.0[span.start].0;

		(start, (self.0[span.end() - 1].1 - start).max(0.0))
	}
}

/// 繰り返しを展開する。
fn expand(list: &TrackList, room: Room, gap: f32) -> Expanded {
	let mut tracks = list.tracks.clone();
	let Some(repeat) = &list.repeat else {
		return Expanded {
			tracks,
			names: list.names.clone(),
			fit: 0..0,
		};
	};

	// 大きさの決まらない列や行と、0の列や行は、1ピクセルとして数える。
	let known = room.size.or(Some(room.max).filter(|max| max.is_finite()));
	let base = room.size;
	let size = |tracks: &[TrackSize]| -> f32 {
		let one = |track: &TrackSize| {
			let resolve = |breadth| match breadth {
				Breadth::Fixed(length) => length.resolve_maybe(base),
				_ => None,
			};
			let (min, max) = (resolve(track.min), resolve(track.max));

			max.or(min).unwrap_or(0.0).max(min.unwrap_or(0.0)).max(1.0) + gap
		};

		tracks.iter().map(one).sum()
	};

	let (outside, each) = (size(&tracks), size(&repeat.tracks));
	let fitting = |size: f32| (size + gap - outside) / each;
	let count = match known {
		Some(size) => (fitting(size) + 0.0001).floor(),
		None => fitting(room.min).ceil(),
	};

	let most = (MAX_TRACKS.saturating_sub(tracks.len()) / repeat.tracks.len()).max(1);
	let len = (count.max(1.0) as usize).min(most) * repeat.tracks.len();
	let added = repeat.tracks.iter().copied().cycle().take(len);

	tracks.splice(repeat.at..repeat.at, added);

	let fit = if repeat.fit {
		repeat.at..repeat.at + len
	} else {
		0..0
	};

	let names = expand_names(list, repeat, len);

	Expanded { tracks, names, fit }
}

/// 親から使う列か行を作る。大きさは親が決めるので、中身に合わせるものとして扱う。
fn inherit(list: &TrackList, inherited: &Inherited) -> Expanded {
	let own = list.subgrid.as_ref();
	let mut names = own.map_or(Vec::new(), |own| own.names(inherited.count));

	names.extend(inherited.names.iter().cloned());

	Expanded {
		tracks: vec![TrackSize::AUTO; inherited.count],
		names,
		fit: 0..0,
	}
}

/// 線の名前を書いた `subgrid` が、範囲を書かずに置かれるとき、名前の数に合う範囲にする。
fn named_span(edges: [Edge; 2], item: &LayoutStyle, axis: usize) -> [Edge; 2] {
	let Some(lines) = item.subgrid(axis).map(|own| own.lines.len()) else {
		return edges;
	};

	match edges {
		[Edge::Auto, Edge::Line(end)] if lines > 2 => [Edge::Span(lines - 1), Edge::Line(end)],
		[start, Edge::Auto] if lines > 2 && !matches!(start, Edge::Span(_)) => {
			[start, Edge::Span(lines - 1)]
		}
		edges => edges,
	}
}

/// 線の名前の番号を、`len` 個の列か行を挿入した後の番号にする。
fn expand_names(list: &TrackList, repeat: &AutoRepeat, len: usize) -> Vec<LineName> {
	let (before, after) = list.names.split_at(repeat.names_before);
	let mut names = before.to_vec();

	for start in (0..len).step_by(repeat.tracks.len()) {
		if names.len() > MAX_NAMES {
			break;
		}

		let own = repeat.names.iter();

		names.extend(own.map(|(line, name)| (repeat.at + start + line, name.clone())));
	}

	names.extend(after.iter().map(|(line, name)| (line + len, name.clone())));
	names
}

/// 並びから外れた子を置くための、決まった線の位置。
pub struct GridLines {
	maps: [LineMap; 2],
	before: [usize; 2],
	positions: [Positions; 2],
}

impl GridLines {
	/// 配置の結果から作る。
	pub fn new(plan: Plan, positions: [Positions; 2]) -> Self {
		Self {
			before: plan.placement.before,
			maps: plan.maps,
			positions,
		}
	}

	/// `lines` の始まりと終わりの位置を、中身の始まりからの距離で返す。`auto` と、ない線は `None`。
	pub fn range(&self, axis: usize, lines: &[GridLine; 2]) -> [Option<f32>; 2] {
		let edges = resolve(lines, &self.maps[axis]);
		let [mut start, mut end] = match edges {
			[Edge::Line(start), Edge::Span(count)] => {
				[Some(start), Some(start.saturating_add(count as i32))]
			}
			[Edge::Span(count), Edge::Line(end)] => {
				[Some(end.saturating_sub(count as i32)), Some(end)]
			}
			edges => edges.map(|edge| match edge {
				Edge::Line(line) => Some(line),
				_ => None,
			}),
		};

		// 逆に書いた線は入れ替え、同じ線なら終わりを捨てる。
		if let (Some(from), Some(to)) = (start, end) {
			if from > to {
				(start, end) = (Some(to), Some(from));
			} else if from == to {
				end = None;
			}
		}

		let tracks = &self.positions[axis].0;
		let index = |line: i32| usize::try_from(line + self.before[axis] as i32).ok();

		[
			start
				.and_then(index)
				.and_then(|line| match tracks.get(line) {
					Some((start, _)) => Some(*start),
					None if line == tracks.len() => tracks.last().map(|(_, end)| *end),
					None => None,
				}),
			end.and_then(index).and_then(|line| match line {
				0 => tracks.first().map(|(start, _)| *start),
				line => tracks.get(line - 1).map(|(_, end)| *end),
			}),
		]
	}
}

impl Plan {
	/// 列と行を展開し、子を置く。
	/// `inherited` は、`subgrid` が親から使う列と行。
	pub fn new(
		style: &LayoutStyle,
		items: &[&LayoutStyle],
		rooms: [Room; 2],
		inherited: &[Option<Rc<Inherited>>; 2],
	) -> Self {
		let grid = style.grid.clone().unwrap_or_default();
		let gap = |axis: usize| {
			let gap = [style.column_gap, style.row_gap][axis];

			gap.resolve(rooms[axis].size.unwrap_or(0.0))
		};
		let expanded = |axis: usize| {
			let list = [&grid.columns, &grid.rows][axis];

			match &inherited[axis] {
				Some(inherited) => inherit(list, inherited),
				None => expand(list, rooms[axis], gap(axis)),
			}
		};
		let (columns, rows) = (expanded(0), expanded(1));
		// 領域が、書かれた列や行より多くを使うこともある。親から使う列や行は増やせない。
		let count = |axis: usize, tracks: &[TrackSize]| match inherited[axis] {
			Some(_) => tracks.len(),
			None => tracks.len().max(grid.areas.size[axis]),
		};
		let counts = [count(0, &columns.tracks), count(1, &rows.tracks)];
		let maps = [
			LineMap::new(&columns.names, &grid.areas, 0, counts[0]),
			LineMap::new(&rows.names, &grid.areas, 1, counts[1]),
		];
		let edges: Vec<_> = (items.iter())
			.map(|item| {
				[0, 1].map(|axis| {
					let lines = [&item.grid_column, &item.grid_row][axis];
					let edges = named_span(resolve(lines, &maps[axis]), item, axis);

					match inherited[axis] {
						Some(_) => clamp_edges(edges, counts[axis]),
						None => edges,
					}
				})
			})
			.collect();
		let flow = Flow {
			column: grid.column_flow,
			dense: grid.dense,
		};
		let mut placement = place_items(&edges, counts, flow);

		for axis in [0, 1] {
			if inherited[axis].is_some() {
				placement.confine(axis, counts[axis]);
			}
		}

		Self {
			style: grid,
			placement,
			explicit: [columns.tracks, rows.tracks],
			fit: [columns.fit, rows.fit],
			maps,
		}
	}

	/// `subgrid` の子が使う範囲の、線の名前を返す。番号は範囲の始まりから数え、`flipped` なら
	/// 終わりから数える。領域は、範囲に入る部分の端の線に名前を付ける。
	pub fn names_within(&self, axis: usize, span: Span, flipped: bool) -> Vec<LineName> {
		let from = span.start as i32 - self.placement.before[axis] as i32;
		let to = from + span.len as i32;
		let mut names = self.maps[axis].within(from, to);

		for (name, area) in &self.style.areas.named {
			let [start, end] = area[axis].map(|line| line as i32);

			if start < to && end > from {
				let edges = [("start", start.max(from)), ("end", end.min(to))];

				names.extend(edges.map(|(side, line)| {
					let line = (line - from) as usize;

					(line, Rc::from(format!("{name}-{side}")))
				}));
			}
		}

		if flipped {
			for (line, name) in &mut names {
				*line = span.len - *line;

				// 並ぶ向きが反対なら、領域の始まりと終わりも入れ替わる。
				if let Some(base) = name.strip_suffix("-start") {
					*name = Rc::from(format!("{base}-end"));
				} else if let Some(base) = name.strip_suffix("-end") {
					*name = Rc::from(format!("{base}-start"));
				}
			}
		}

		// 同じ指定を等しいと判定できるように、順番をそろえる。
		crate::sort::by(&mut names, Ord::cmp);
		names.dedup();
		names
	}

	/// 高さが決まると大きさが変わりうる、割合か `fr` の行や間隔があるかを返す。
	pub fn depends_on_height(&self, style: &LayoutStyle) -> bool {
		let percent = |length: &Length| length.has_percent();
		let breadth = |size: &Breadth| match size {
			Breadth::Fixed(length) => percent(length),
			Breadth::Flex(_) => true,
			_ => false,
		};
		let mut tracks = self.explicit[1].iter().chain(&self.style.auto_rows);

		percent(&style.row_gap)
			|| tracks.any(|track| {
				breadth(&track.min)
					|| breadth(&track.max)
					|| track.limit.as_ref().is_some_and(percent)
			})
	}

	/// 1つの方向の列か行を、増えた分も含めて作る。
	pub fn tracks(&self, axis: usize, available: Option<f32>) -> Vec<Track> {
		let auto = [&self.style.auto_columns, &self.style.auto_rows][axis];
		let (before, explicit) = (self.placement.before[axis], &self.explicit[axis]);
		let size = |index: usize| match index.checked_sub(before) {
			// 前に増やす列や行は、指定された範囲に近い方から逆順に使う。
			None => &auto[auto.len() - 1 - (before - index - 1) % auto.len()],
			Some(index) => (explicit.get(index))
				.unwrap_or_else(|| &auto[(index - explicit.len()) % auto.len()]),
		};
		let mut tracks: Vec<Track> = (0..self.placement.counts[axis])
			.map(|index| Track::new(size(index), available))
			.collect();

		if self.fit[axis].is_empty() {
			return tracks;
		}

		let mut used = vec![false; tracks.len()];

		for area in &self.placement.areas {
			used[area[axis].start..area[axis].end()].fill(true);
		}

		for index in self.fit[axis].clone() {
			if !used[before + index] {
				tracks[before + index].collapse();
			}
		}

		tracks
	}
}
