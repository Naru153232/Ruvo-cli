//! 書かれた列と行を展開し、子を置く場所と、決まった列と行の位置をまとめる。

use std::ops::Range;
use std::rc::Rc;

use super::names::{LineMap, resolve};
use super::placement::{Edge, Flow, Placement, Span, place_items};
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
	pub fn new(style: &LayoutStyle, items: &[&LayoutStyle], rooms: [Room; 2]) -> Self {
		let grid = style.grid.clone().unwrap_or_default();
		let gap = |axis: usize| {
			let gap = [style.column_gap, style.row_gap][axis];

			gap.resolve(rooms[axis].size.unwrap_or(0.0))
		};
		let columns = expand(&grid.columns, rooms[0], gap(0));
		let rows = expand(&grid.rows, rooms[1], gap(1));
		// 領域が、書かれた列や行より多くを使うこともある。
		let counts = [
			columns.tracks.len().max(grid.areas.size[0]),
			rows.tracks.len().max(grid.areas.size[1]),
		];
		let maps = [
			LineMap::new(&columns.names, &grid.areas, 0, counts[0]),
			LineMap::new(&rows.names, &grid.areas, 1, counts[1]),
		];
		let edges: Vec<_> = (items.iter())
			.map(|item| {
				[
					resolve(&item.grid_column, &maps[0]),
					resolve(&item.grid_row, &maps[1]),
				]
			})
			.collect();
		let flow = Flow {
			column: grid.column_flow,
			dense: grid.dense,
		};
		let placement = place_items(&edges, counts, flow);

		Self {
			style: grid,
			placement,
			explicit: [columns.tracks, rows.tracks],
			fit: [columns.fit, rows.fit],
			maps,
		}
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
