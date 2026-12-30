//! 親の Grid の列や行を使う `subgrid`。
//!
//! 中の子が必要とする大きさは、親の列や行を決めるときに、端の余白と間隔の差を足して一緒に数える。
//! 親の線の位置が決まったら、中の要素に `Inherited` として渡し、中の要素はその線の間に子を置く。

use std::rc::Rc;

use ruvo_platform::NodeId;

use super::placement::Span;
use super::plan::{Plan, Positions, Room};
use super::tracks::{Need, Track};
use super::{Child, content_rooms};
use crate::css::grid::LineName;
use crate::css::style::{Display, LayoutStyle, Style};
use crate::layout::{Edges, Item, Layouter};

/// 親から使う、1つの方向の列か行。向きは、使う側の始まりから数える。
#[derive(Debug, Clone, PartialEq)]
pub struct Inherited {
	pub count: usize,
	pub names: Vec<LineName>,
	/// 親の間隔。
	pub gap: f32,
	/// 占める場所の端から測った、それぞれの始まりと終わり。親の大きさが決まるまでは `None`。
	lines: Option<Vec<(f32, f32)>>,
}

/// 大きさを決めている一番外側の Grid から見た、子を並べる Grid の範囲。
#[derive(Clone, Copy)]
pub(super) struct Shared {
	start: usize,
	len: usize,
	/// 両端の子に加える、間にある要素の余白と枠線。
	outer: [f32; 2],
	/// 一番外側の間隔と、自分の間隔。
	gap: f32,
	own_gap: f32,
	/// 並ぶ向きが、一番外側と反対か。
	flipped: bool,
}

impl Inherited {
	/// 中身の始まりから測った位置を返す。`before` は、場所の端から中身までの距離。
	/// 間隔が親と違うときは、線の両側を同じだけ動かす。
	fn positions(&self, before: f32, size: f32, gap: f32) -> Option<Positions> {
		let lines = self.lines.as_ref()?;
		let shift = (self.gap - gap) / 2.0;
		let last = lines.len().saturating_sub(1);
		let positions = lines.iter().enumerate().map(|(index, (start, end))| {
			let start = match index {
				0 => 0.0,
				_ => start - before - shift,
			};
			let end = match index == last {
				true => size,
				false => end - before + shift,
			};

			(start, end.max(start))
		});

		Some(Positions::from_lines(positions.collect()))
	}
}

impl Shared {
	/// 親と共有しない Grid の全体を作る。
	pub fn whole(len: usize, gap: f32) -> Self {
		Self {
			start: 0,
			len,
			outer: [0.0; 2],
			gap,
			own_gap: gap,
			flipped: false,
		}
	}

	/// 一番外側の間隔を返す。
	pub fn gap(&self) -> f32 {
		self.gap
	}

	/// 自分の列や行の範囲を、一番外側での範囲にする。
	pub fn span(&self, own: Span) -> Span {
		let start = match self.flipped {
			true => self.len - own.end(),
			false => own.start,
		};

		Span {
			start: self.start + start,
			len: own.len,
		}
	}

	/// 一番外側での範囲 `span` に置く子の両側に、加える大きさを返す。
	fn sides(&self, span: Span) -> [f32; 2] {
		let half = (self.own_gap - self.gap) / 2.0;
		let at_edge = [
			span.start == self.start,
			span.end() == self.start + self.len,
		];

		[0, 1].map(|side| {
			if at_edge[side] {
				self.outer[side]
			} else {
				half
			}
		})
	}

	/// 加える大きさの合計を返す。
	pub fn extra(&self, span: Span) -> f32 {
		self.sides(span).iter().sum()
	}

	/// 中にある `subgrid` の子の範囲を作る。`basis` は割合の余白の基準、`gap` は子の間隔。
	fn nested(&self, child: &Child, axis: usize, basis: f32, gap: f32) -> Self {
		let span = self.span(child.area[axis]);
		let sides = self.sides(span);
		let mut frame = child.frame(axis, basis);

		if self.flipped {
			frame.reverse();
		}

		Self {
			start: span.start,
			len: span.len,
			outer: [sides[0] + frame[0], sides[1] + frame[1]],
			gap: self.gap,
			own_gap: gap,
			flipped: self.flipped != child.is_flipped(axis),
		}
	}

	/// 端の余白と枠線だけで必要になる大きさを加える。子がなくても、端の列や行はこれより狭くしない。
	fn edge_needs(&self, needs: &mut Vec<Need>) {
		let mut add = |start: usize, size: f32| {
			needs.push(Need {
				span: Span { start, len: 1 },
				minimum: size,
				min_content: size,
				max_content: size,
			});
		};

		if self.len == 1 {
			add(self.start, self.outer[0] + self.outer[1]);
		} else {
			add(self.start, self.outer[0]);
			add(self.start + self.len - 1, self.outer[1]);
		}
	}
}

impl Child {
	/// 並ぶ向きが親と反対かを返す。行の向きは変わらない。
	fn is_flipped(&self, axis: usize) -> bool {
		axis == 0 && self.turned
	}

	/// 親の始まりと終わりの側の、外側の余白、枠線、内側の余白の合計を返す。
	fn frame(&self, axis: usize, basis: f32) -> [f32; 2] {
		let edges = Edges::new(&self.style.layout, basis);
		let margins = self.margins(axis, basis);
		let sides = [[3, 1], [0, 2]][axis];
		let mut frame = [0, 1].map(|at| margins[at].unwrap_or(0.0) + edges.side(sides[at]));

		if axis == 0 && self.parent_rtl {
			frame.reverse();
		}

		frame
	}
}

impl Layouter<'_> {
	/// 親の列か行を使うなら、その内容を返す。親が Grid でなければ、`subgrid` は `none` と同じになる。
	pub(super) fn inherited(&self, id: NodeId, axis: usize) -> Option<Rc<Inherited>> {
		let node = &self.tree.nodes[&id];

		node.style.layout.subgrid(axis)?;

		let parent = self.tree.box_parent(id)?;
		let is_item = !node.style.layout.is_out_of_flow()
			&& self.tree.nodes[&parent].style.layout.display == Display::Grid;

		node.layout.shared_tracks[axis].clone().filter(|_| is_item)
	}

	/// 列か行の間隔を返す。書いていない `subgrid` では、親の間隔になる。
	pub(super) fn track_gap(&self, id: NodeId, style: &LayoutStyle, axis: usize, base: f32) -> f32 {
		let (gap, is_own) = match axis {
			0 => (style.column_gap, style.own_column_gap),
			_ => (style.row_gap, style.own_row_gap),
		};

		match self.inherited(id, axis) {
			Some(inherited) if !is_own => inherited.gap,
			_ => gap.resolve(base),
		}
	}

	/// 列と行を展開し、子を置く場所を決めて `children` に書き込む。
	pub(super) fn place_grid(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		children: &mut [Child],
		rooms: [Room; 2],
	) -> Plan {
		let inherited = [0, 1].map(|axis| self.inherited(id, axis));
		let items: Vec<_> = children.iter().map(|child| &child.style.layout).collect();
		let plan = Plan::new(style, &items, rooms, &inherited);

		for (child, area) in children.iter_mut().zip(&plan.placement.areas) {
			child.area = *area;
		}

		for axis in [0, 1] {
			let gap = self.track_gap(id, style, axis, rooms[axis].size.unwrap_or(0.0));

			self.share_tracks(children, &plan, (axis, gap), None);
		}

		plan
	}

	/// `subgrid` の子に、使う列か行を渡す。位置が決まる前は、名前と数だけを渡す。
	pub(super) fn share_tracks(
		&mut self,
		children: &[Child],
		plan: &Plan,
		(axis, gap): (usize, f32),
		positions: Option<&Positions>,
	) {
		for child in children {
			let (true, Item::Node(node)) = (child.subgrid[axis], child.item) else {
				continue;
			};
			let (span, flipped) = (child.area[axis], child.is_flipped(axis));
			let old = self.tree.nodes[&node].layout.shared_tracks[axis].as_deref();
			let mut new = Inherited {
				count: span.len,
				names: plan.names_within(axis, span, flipped),
				gap,
				lines: positions.map(|positions| positions.within(span, flipped)),
			};

			// 前の位置がまだ使えそうなら残し、同じ結果になったときに計算し直さない。
			if new.lines.is_none()
				&& let Some(old) = old
				&& (old.count, old.gap, &old.names) == (new.count, new.gap, &new.names)
			{
				new.lines.clone_from(&old.lines);
			}

			if old == Some(&new) {
				continue;
			}

			let layout = &mut self.node(node).layout;

			layout.shared_tracks[axis] = Some(Rc::new(new));
			layout.cache.clear();
		}
	}

	/// 列の位置を決め、`subgrid` の子に渡す。`basis` は、自分の割合の余白の基準。
	pub(super) fn grid_columns(
		&mut self,
		id: NodeId,
		style: &Style,
		(plan, children): (&Plan, &[Child]),
		width: f32,
		(edges, basis): (&Edges, f32),
	) -> Positions {
		let layout = &style.layout;
		let gap = self.track_gap(id, layout, 0, width);
		let side = if style.text.rtl { 1 } else { 3 };
		let margin = layout.margin[side].map_or(0.0, |margin| margin.resolve(basis));
		let columns = self
			.inherited(id, 0)
			.and_then(|inherited| inherited.positions(margin + edges.side(side), width, gap))
			.unwrap_or_else(|| {
				let space = super::Space::Definite(width);
				let tracks = self.size_columns(id, layout, plan, children, (gap, space));
				let justify = layout.justify_content.along(true, false, style.text.rtl);

				Positions::new(&tracks, gap, justify, width)
			});

		self.share_tracks(children, plan, (0, gap), Some(&columns));
		columns
	}

	/// 親の行を使うなら、その位置を返す。
	pub(super) fn inherited_rows(
		&self,
		id: NodeId,
		style: &LayoutStyle,
		(height, gap): (Option<f32>, f32),
		(edges, basis): (&Edges, f32),
	) -> Option<Positions> {
		let margin = style.margin[0].map_or(0.0, |margin| margin.resolve(basis));

		self.inherited(id, 1)?
			.positions(margin + edges.side(0), height?, gap)
	}

	/// `subgrid` の子が、一番外側の列に必要とする大きさを集める。
	pub(super) fn subgrid_columns(
		&mut self,
		node: NodeId,
		child: &Child,
		shared: Shared,
		tracks: (&[Track], Option<f32>),
		needs: &mut Vec<Need>,
	) {
		let style = child.style.clone();
		let mut children = self.grid_children(node);

		self.place_grid(
			node,
			&style.layout,
			&mut children,
			content_rooms(&style.layout),
		);

		let gap = self.track_gap(node, &style.layout, 0, 0.0);
		let shared = shared.nested(child, 0, 0.0, gap);

		shared.edge_needs(needs);
		self.column_needs(node, &children, shared, tracks, needs);
	}

	/// `subgrid` の子が、一番外側の行に必要とする大きさを集める。`area` は、子を置く場所の幅。
	pub(super) fn subgrid_rows(
		&mut self,
		node: NodeId,
		(child, area): (&Child, f32),
		shared: Shared,
		tracks: (&[Track], Option<f32>),
		needs: &mut Vec<Need>,
	) {
		let style = child.style.clone();
		let edges = Edges::new(&style.layout, area);
		let width = (child.width - edges.x()).max(0.0);
		let [_, rows] = content_rooms(&style.layout);
		let mut children = self.grid_children(node);
		let rooms = [Room::definite(width), rows];
		let plan = self.place_grid(node, &style.layout, &mut children, rooms);
		let columns = self.grid_columns(node, &style, (&plan, &children), width, (&edges, area));
		let gap = self.track_gap(node, &style.layout, 1, 0.0);
		let shared = shared.nested(child, 1, area, gap);

		shared.edge_needs(needs);
		self.row_needs(
			node,
			&style.layout,
			(&mut children, &columns),
			shared,
			tracks,
			needs,
		);
	}
}
