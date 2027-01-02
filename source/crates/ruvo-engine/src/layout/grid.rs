//! Gridの配置。
//!
//! `plan` が列と行を展開し、`names` が線の名前を番号にし、`placement` が子を置く場所を選び、`tracks` が列と行の大きさを決める。
//! `subgrid` は、親の列や行を使う子を扱う。このファイルは、
//! 子が必要とする大きさを調べて両方に渡し、決まった場所の中で子を揃える。
//! 列の幅をすべて決めてから、その幅での高さを調べて行を決める。

mod names;
mod placement;
mod plan;
mod subgrid;
mod tracks;

use std::rc::Rc;

use ruvo_platform::{NodeId, Rect};

use self::placement::Span;
pub use self::plan::GridLines;
use self::plan::{Plan, Positions, Room};
pub use self::subgrid::Inherited;
use self::subgrid::Shared;
use self::tracks::{Need, Space, Track, fixed_total, size_tracks, total};
use super::flex::{limit, sum};
use super::intrinsic::Fit;
use super::{Constraint, Edges, Item, Layouter, Output, Pass, outer_size, ratio_width};

use crate::css::style::{Align, Justify, LayoutStyle, Style};
use crate::css::value::Length;
use crate::overflow::Bounds;

/// 並べている途中の子。
struct Child {
	item: Item,
	style: Rc<Style>,
	/// 幅を高さで割った比。
	ratio: Option<f32>,
	is_image: bool,
	/// 書字方向が親と反対か。
	turned: bool,
	parent_rtl: bool,
	/// 列と行のそれぞれで、親の線を使うか。
	subgrid: [bool; 2],
	/// 列と行の範囲。
	area: [Span; 2],
	width: f32,
	/// 基線を揃えるために上に空ける高さ。
	shift: f32,
}

impl Child {
	/// 前と後ろの外側の余白を返す。`auto` は `None`。`axis` は0が横、1が縦。
	fn margins(&self, axis: usize, basis: f32) -> [Option<f32>; 2] {
		let sides = [[3, 1], [0, 2]][axis];

		sides.map(|side| self.style.layout.margin[side].map(|margin| margin.resolve(basis)))
	}

	/// 揃え方を返す。
	fn align(&self, parent: &LayoutStyle, axis: usize) -> Align {
		let own = &self.style.layout;

		// 親の線を使う向きでは、いつも場所いっぱいに広げる。
		if self.subgrid[axis] {
			return Align::Stretch;
		}

		match axis {
			0 => (own.justify_self.unwrap_or(parent.justify_items))
				.across(self.parent_rtl)
				.along(false, self.turned),
			_ => (own.align_self.unwrap_or(parent.align_items)).along(false, false),
		}
	}

	/// 基線を揃える子かを返す。縦の余白が `auto` の子は、余白で位置が決まるので揃えない。
	fn shares_baseline(&self, parent: &LayoutStyle) -> bool {
		self.align(parent, 1) == Align::Baseline && self.margins(1, 0.0).iter().all(Option::is_some)
	}

	/// 高さを最小と最大の指定に収める。`inner` は置く場所の大きさ。
	fn limit_height(&self, height: f32, inner: [Option<f32>; 2]) -> f32 {
		let style = &self.style.layout;
		let size = |length| self.outer(length, inner[1], 1, inner[0].unwrap_or(0.0));

		limit(height, (size(style.min_height), size(style.max_height)))
	}

	/// 場所いっぱいに伸ばすかを返す。縦横比で決まる大きさは伸ばさない。
	fn stretches(&self, parent: &LayoutStyle, axis: usize) -> bool {
		let keeps_ratio = if axis == 0 {
			self.is_image
		} else {
			self.ratio.is_some()
		};

		self.align(parent, axis) == Align::Stretch
			&& self.margins(axis, 0.0).iter().all(Option::is_some)
			&& !keeps_ratio
	}

	/// 指定された長さを、余白と枠線を含む大きさにする。`basis` は場所の幅。
	fn outer(
		&self,
		length: Option<Length>,
		base: Option<f32>,
		axis: usize,
		basis: f32,
	) -> Option<f32> {
		let style = &self.style.layout;
		let edges = Edges::new(style, basis);
		let edges = if axis == 0 { edges.x() } else { edges.y() };

		outer_size(length, base, style.border_box, edges)
	}
}

impl Layouter<'_> {
	/// 子を並べ、自分の高さを返す。
	pub(super) fn grid(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		constraint: Constraint,
		edges: &Edges,
	) -> Output {
		let width = (constraint.width - edges.x()).max(0.0);
		let height = constraint
			.height
			.map(|height| (height - edges.y()).max(0.0));
		let room = Room {
			size: height,
			min: (constraint.min_height - edges.y()).max(0.0),
			max: (constraint.max_height - edges.y()).max(0.0),
		};
		let mut children = self.grid_children(id);
		let plan = self.place_grid(id, style, &mut children, [Room::definite(width), room]);
		let whole = self.style(id);
		let frame = (edges, constraint.basis);
		let columns = self.grid_columns(id, &whole, (&plan, &children), width, frame);
		let gap = self.track_gap(id, style, 1, height.unwrap_or(0.0));
		let (rows, inner) = match self.inherited_rows(id, style, (height, gap), frame) {
			Some(rows) => {
				let tracks = plan.tracks(1, height);
				let shared = Shared::whole(tracks.len(), gap);
				let own = (&mut children[..], &columns);

				// 行はもう決まっているので、子の幅と基線のずれだけを使う。
				self.row_needs(id, style, own, shared, (&tracks, height), &mut Vec::new());
				(rows, height.unwrap_or(0.0))
			}
			None => self.own_rows(id, style, (&plan, &mut children), &columns, (room, gap)),
		};

		// 割合の間隔は、中身から決まった高さで解き直している。
		let gap = self.track_gap(id, style, 1, inner);

		self.share_tracks(&children, &plan, (1, gap), Some(&rows));

		let (reach, baseline) = self.finish_grid(id, style, &children, [&columns, &rows], edges);
		let height = (constraint.height)
			.unwrap_or(inner + edges.y())
			.clamp(constraint.min_height, constraint.max_height);

		let holds_absolute = self.items(id).iter().any(|item| match item {
			Item::Node(child) => self.tree.nodes[child].style.layout.is_out_of_flow(),
			Item::Run(_) => false,
		});
		let lines = holds_absolute.then(|| Rc::new(GridLines::new(plan, [columns, rows])));

		self.node(id).layout.grid_lines = lines;
		self.node(id).layout.flow = reach;
		Output {
			height,
			baseline: baseline.unwrap_or(height),
		}
	}

	/// 自分の行の位置と、中身の高さを決める。
	fn own_rows(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		(plan, children): (&Plan, &mut [Child]),
		columns: &Positions,
		(room, gap): (Room, f32),
	) -> (Positions, f32) {
		let height = room.size;
		let space = height.map_or(
			Space::MaxContent {
				min: room.min,
				max: room.max,
			},
			Space::Definite,
		);
		let mut tracks = self.size_rows(id, style, plan, children, columns, (gap, space));
		let inner = height.unwrap_or(total(&tracks, gap).clamp(room.min, room.max.max(room.min)));
		// 中身から全体の高さが決まったので、割合と `fr` を、その高さで解き直す。
		let mut gap = gap;

		if height.is_none() && plan.depends_on_height(style) {
			gap = style.row_gap.resolve(inner);
			let space = Space::Definite(inner);

			tracks = self.size_rows(id, style, plan, children, columns, (gap, space));
		}

		let rtl = self.style(id).text.rtl;
		let rows = Positions::new(
			&tracks,
			gap,
			style.align_content.along(false, false, rtl),
			inner,
		);

		(rows, inner)
	}

	/// 余白と枠線を除いた、中身で決まる幅を返す。
	pub(super) fn grid_width(&mut self, id: NodeId, style: &LayoutStyle, fit: Fit) -> f32 {
		let mut children = self.grid_children(id);
		let plan = self.place_grid(id, style, &mut children, content_rooms(style));
		let space = match fit {
			Fit::Min => Space::MinContent,
			Fit::Max => Space::MaxContent {
				min: 0.0,
				max: f32::INFINITY,
			},
		};
		let gap = self.track_gap(id, style, 0, 0.0);

		total(
			&self.size_columns(id, style, &plan, &children, (gap, space)),
			gap,
		)
	}

	/// 並びに入る子を、置く順に集める。
	fn grid_children(&mut self, id: NodeId) -> Vec<Child> {
		let mut children = Vec::new();
		let rtl = self.style(id).text.rtl;

		for item in self.items(id).iter() {
			let (style, ratio, is_image) = match item {
				Item::Node(child) => {
					let style = self.style(*child);

					if style.layout.is_out_of_flow() {
						continue;
					}

					let ratio = self.aspect_ratio(*child, &style);

					let is_image = matches!(self.tree.nodes[child].tag(), "image" | "svg");

					(style, ratio, is_image)
				}
				Item::Run(_) => (Style::initial(), None, false),
			};

			children.push(Child {
				item: *item,
				turned: matches!(item, Item::Node(_)) && style.text.rtl != rtl,
				parent_rtl: rtl,
				subgrid: [0, 1].map(|axis| style.layout.subgrid(axis).is_some()),
				style,
				ratio,
				is_image,
				area: Default::default(),
				width: 0.0,
				shift: 0.0,
			});
		}

		crate::sort::by_key(&mut children, |child| child.style.layout.order);
		children
	}

	/// 列の幅を決める。
	fn size_columns(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		plan: &Plan,
		children: &[Child],
		(gap, space): (f32, Space),
	) -> Vec<Track> {
		let available = match space {
			Space::Definite(size) => Some(size),
			_ => None,
		};
		let mut tracks = plan.tracks(0, available);
		let mut needs = Vec::new();

		let shared = Shared::whole(tracks.len(), gap);

		self.column_needs(id, children, shared, (&tracks, available), &mut needs);

		let stretch = style.justify_content == Justify::Stretch;

		size_tracks(&mut tracks, &mut needs, gap, space, stretch);
		tracks
	}

	/// 子が列に必要とする大きさを集める。`shared` は、`tracks` の中の並べる範囲。
	fn column_needs(
		&mut self,
		id: NodeId,
		children: &[Child],
		shared: Shared,
		(tracks, available): (&[Track], Option<f32>),
		needs: &mut Vec<Need>,
	) {
		for child in children {
			if child.subgrid[0]
				&& let Item::Node(node) = child.item
			{
				self.subgrid_columns(node, child, shared, (tracks, available), needs);
				continue;
			}

			let span = shared.span(child.area[0]);
			let own = &tracks[span.start..span.end()];
			let intrinsic = own
				.iter()
				.any(|t| t.has_intrinsic_min() || t.has_intrinsic_max());
			let content = available.is_none() || own.iter().any(Track::needs_max_content);

			if !intrinsic && !content {
				continue;
			}

			let mut width = |fit| self.contribution(id, child.item, fit, None).unwrap_or(0.0);
			let min_content = width(Fit::Min);
			let max_content = if content {
				width(Fit::Max)
			} else {
				min_content
			};
			let extra = shared.extra(span);

			needs.push(Need {
				span,
				minimum: minimum(child, own, 0, (min_content, shared.gap())) + extra,
				min_content: min_content + extra,
				max_content: max_content + extra,
			});
		}
	}

	/// 子の幅を決め、その幅での高さから行の高さを決める。
	fn size_rows(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		plan: &Plan,
		children: &mut [Child],
		columns: &Positions,
		(gap, space): (f32, Space),
	) -> Vec<Track> {
		let available = match space {
			Space::Definite(size) => Some(size),
			_ => None,
		};
		let mut tracks = plan.tracks(1, available);
		let mut needs = Vec::new();
		let shared = Shared::whole(tracks.len(), gap);

		self.row_needs(
			id,
			style,
			(children, columns),
			shared,
			(&tracks, available),
			&mut needs,
		);

		let stretch = style.align_content == Justify::Stretch;

		size_tracks(&mut tracks, &mut needs, gap, space, stretch);
		tracks
	}

	/// 子の幅と基線のずれを決め、行に必要とする大きさを集める。`shared` は、`tracks` の中の並べる範囲。
	fn row_needs(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		(children, columns): (&mut [Child], &Positions),
		shared: Shared,
		(tracks, available): (&[Track], Option<f32>),
		needs: &mut Vec<Need>,
	) {
		let rows = children.iter().map(|child| child.area[1].end()).max();
		// 行ごとの、揃える基線の一番低い位置。
		let mut baselines = vec![0.0_f32; rows.unwrap_or(0)];
		let mut measured = Vec::with_capacity(children.len());

		for child in children.iter_mut() {
			let area = columns.area(child.area[0]).1;
			let span = shared.span(child.area[1]);
			let own = &tracks[span.start..span.end()];
			let aligned = child.shares_baseline(style);
			let needed = aligned
				|| (own.iter()).any(|track| {
					track.has_intrinsic_min()
						|| track.has_intrinsic_max()
						|| (available.is_none() && track.flex().is_some())
				});

			child.width = self.grid_item_width(id, style, child, area);

			if needed
				&& child.subgrid[1]
				&& let Item::Node(node) = child.item
			{
				self.subgrid_rows(node, (child, area), shared, (tracks, available), needs);
				measured.push(None);
				continue;
			}

			if !needed {
				measured.push(None);
				continue;
			}

			let (height, above) = self.measure_grid_item(id, child, area);

			if aligned {
				let line = &mut baselines[child.area[1].start];

				*line = line.max(above);
			}

			measured.push(Some((height, above, aligned)));
		}

		for (child, measured) in children.iter_mut().zip(measured) {
			let Some((mut height, above, aligned)) = measured else {
				continue;
			};

			if aligned {
				child.shift = baselines[child.area[1].start] - above;
				height += child.shift;
			}

			let span = shared.span(child.area[1]);
			let own = &tracks[span.start..span.end()];
			let extra = shared.extra(span);

			needs.push(Need {
				span,
				minimum: minimum(child, own, 1, (height, shared.gap())) + extra,
				min_content: height + extra,
				max_content: height + extra,
			});
		}
	}

	/// 幅の決まった子の、外側の余白を含む高さと、上端から基線までの距離を返す。
	fn measure_grid_item(&mut self, id: NodeId, child: &Child, area: f32) -> (f32, f32) {
		let inner = [Some(area), None];
		let size = (child.width, self.grid_item_height(id, child, inner));
		let output = self.item_height(
			id,
			child.item,
			&child.style.layout,
			size,
			inner,
			Pass::Measure,
		);
		let margins = child.margins(1, area);

		(
			output.height + sum(margins),
			output.baseline + margins[0].unwrap_or(0.0),
		)
	}

	/// 幅が `area` の場所に置く子の幅を返す。
	fn grid_item_width(
		&mut self,
		id: NodeId,
		parent: &LayoutStyle,
		child: &Child,
		area: f32,
	) -> f32 {
		let own = &child.style.layout;
		let size = |length| child.outer(length, Some(area), 0, area);
		let room = (area - sum(child.margins(0, area))).max(0.0);

		// 親の列を使うので、自分の幅の指定は効かない。
		if child.subgrid[0] {
			return room;
		}

		let height = child.outer(own.height, None, 1, area);
		let width = (size(own.width))
			.or_else(|| {
				let edges = Edges::new(own, area);
				let width = ratio_width(own, child.ratio?, height?, [edges.x(), edges.y()]);

				Some(self.at_least_content(id, child.item, own, width))
			})
			.or_else(|| child.stretches(parent, 0).then_some(room))
			.unwrap_or_else(|| self.fit_width(id, child.item, room, None));

		limit(width, (size(own.min_width), size(own.max_width)))
	}

	/// 指定や縦横比で決まる子の高さを返す。中身に合わせるなら `None`。
	fn grid_item_height(
		&mut self,
		id: NodeId,
		child: &Child,
		inner: [Option<f32>; 2],
	) -> Option<f32> {
		let own = &child.style.layout;

		// 親の行を使うので、自分の高さの指定は効かない。
		if child.subgrid[1] {
			let margins = child.margins(1, inner[0].unwrap_or(0.0));

			return inner[1].map(|height| (height - sum(margins)).max(0.0));
		}

		let specified = child.outer(own.height, inner[1], 1, inner[0].unwrap_or(0.0));

		if specified.is_some() || child.is_image {
			// 中身の割合の基準にもなるので、渡す前に最小と最大に収める。
			return specified.map(|height| child.limit_height(height, inner));
		}

		let height = child.limit_height(child.width / child.ratio?, inner);

		if own.min_height.is_some() || own.scrolls() {
			return Some(height);
		}

		// 最小の指定がなければ、縦横比を守るより中身が収まることを優先する。
		let size = (child.width, None);
		let content = self.item_height(id, child.item, own, size, inner, Pass::Natural);

		Some(child.limit_height(height.max(content.height), inner))
	}

	/// 決まった場所の中に子を置く。はみ出す右下と、最初の行の基線を返す。
	fn finish_grid(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		children: &[Child],
		[columns, rows]: [&Positions; 2],
		edges: &Edges,
	) -> (Bounds, Option<f32>) {
		// 子のない列や行にもスクロールできるように、列と行の終わりも含める。
		let mut reach = Bounds {
			left: edges.side(3),
			top: edges.side(0),
			right: edges.side(3) + columns.end(),
			bottom: edges.side(0) + rows.end(),
		};
		let mut first: Option<((usize, bool, usize), f32)> = None;
		let rtl = self.tree.nodes[&id].style.text.rtl;

		for child in children {
			let (left, width) = columns.area(child.area[0]);
			let (top, height) = rows.area(child.area[1]);
			let inner = [Some(width), Some(height)];
			let mut margins = [child.margins(0, width), child.margins(1, width)];

			// 置いた後に左右を裏返すので、余白も入れ替えておく。
			if rtl {
				margins[0].reverse();
			}

			let own = self.grid_item_height(id, child, inner);
			let own = own.or_else(|| {
				let room = (height - sum(margins[1])).max(0.0);

				(child.stretches(style, 1)).then(|| child.limit_height(room, inner))
			});
			let layout = &child.style.layout;
			let size = (child.width, own);
			let output = self.item_height(id, child.item, layout, size, inner, Pass::Measure);
			let x = align(child.align(style, 0), margins[0], width - child.width);
			let y = align(child.align(style, 1), margins[1], height - output.height);
			let rect = Rect::new(
				edges.side(3) + left + x,
				edges.side(0) + top + y + child.shift,
				child.width,
				output.height,
			);
			let end = self.finish_item(id, child.item, layout, (rect, own), inner);

			reach = reach.union(end);
			let aligned = child.shares_baseline(style);
			let key = (child.area[1].start, !aligned, child.area[0].start);

			if first.is_none_or(|(best, _)| key < best) {
				first = Some((key, rect.y + output.baseline));
			}
		}

		(reach, first.map(|(_, baseline)| baseline))
	}
}

/// 中身で大きさを決めるときの、列と行の全体の範囲を返す。
fn content_rooms(style: &LayoutStyle) -> [Room; 2] {
	let edges = Edges::new(style, 0.0);
	let inner = |length, edges: f32| {
		let outer = outer_size(length, None, style.border_box, edges);

		outer.map(|size| (size - edges).max(0.0))
	};
	let limits = |min, max, edges| Room {
		size: None,
		min: inner(min, edges).unwrap_or(0.0),
		max: inner(max, edges).unwrap_or(f32::INFINITY),
	};

	[
		limits(style.min_width, style.max_width, edges.x()),
		// 行の数で子の置き場所が変わるので、わかっている高さは行の計算に使う。
		inner(style.height, edges.y()).map_or(
			limits(style.min_height, style.max_height, edges.y()),
			Room::definite,
		),
	]
}

/// 子をこれより小さくできない大きさを、外側の余白も含めて返す。
/// `content` は中身の大きさ、`gap` は列や行の間隔。
fn minimum(child: &Child, tracks: &[Track], axis: usize, (content, gap): (f32, f32)) -> f32 {
	if matches!(child.item, Item::Run(_)) {
		return content;
	}

	let style = &child.style.layout;
	let (size, other, min) = match axis {
		0 => (style.width, style.height, style.min_width),
		_ => (style.height, style.width, style.min_height),
	};
	let is_definite =
		|length: Option<Length>| length.is_some_and(|length| length.resolve_maybe(None).is_some());

	if is_definite(size) || (child.ratio.is_some() && is_definite(other)) {
		return content;
	}

	let edges = Edges::new(style, 0.0);
	let edges = if axis == 0 { edges.x() } else { edges.y() };
	let least = child.outer(min, None, axis, 0.0).unwrap_or(edges) + sum(child.margins(axis, 0.0));
	let automatic = tracks.iter().any(Track::has_auto_min)
		&& (tracks.len() == 1 || tracks.iter().all(|track| track.flex().is_none()));

	match min.is_some() || style.scrolls() || !automatic {
		true => least,
		// 最大が固定なら、中身のためにその合計を超えることはない。
		false => content.min(fixed_total(tracks, gap)).max(least),
	}
}

/// 場所の始まりから子までの距離を返す。`free` は、外側の余白を含めない余り。
fn align(align: Align, margins: [Option<f32>; 2], free: f32) -> f32 {
	let free = free - sum(margins);
	let start = margins[0].unwrap_or(0.0);

	match margins {
		[None, None] => free.max(0.0) / 2.0,
		[None, Some(_)] => free.max(0.0),
		[Some(_), None] => start,
		_ => match align {
			Align::Center => start + free / 2.0,
			Align::End | Align::FlexEnd | Align::SelfEnd => start + free,
			_ => start,
		},
	}
}
