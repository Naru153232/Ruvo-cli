//! Flexboxと、縦に積むだけのブロックの配置。
//!
//! ブロックは、伸び縮みしない縦のFlexboxとして扱う。余白の相殺はしない。

mod float;

use std::ops::Range;
use std::rc::Rc;

use ruvo_platform::{NodeId, Rect, TextAlign};

use super::intrinsic::Fit;
use super::{Constraint, Edges, Item, Layouter, Output, Pass, outer_size, ratio_width};

use crate::css::style::{
	Align, Direction, Display, Justify, LayoutStyle, Outer, Style, VerticalAlign, Wrap,
};
use crate::overflow::Bounds;

/// `vertical-align: sub` で下げる、親の文字の大きさに対する割合。ブラウザと同じ値。
const SUB_SHIFT: f32 = 0.2;
/// `vertical-align: super` で上げる割合。
const SUPER_SHIFT: f32 = 1.0 / 3.0;

/// 並べ方。長さは主軸(並べる向き)と交差軸で表す。
#[derive(Clone, Copy)]
struct Flow {
	row: bool,
	reverse: bool,
	/// 右から左の向きか。置いた後に `mirror` が左右を裏返す。
	rtl: bool,
	block: bool,
	/// ブロックの子に `inline-block` などがあり、行に並べる。
	lines: bool,
	/// 縦に並べる子の高さを、位置を決めるときまで調べない。
	deferred: bool,
	wrap: Wrap,
	justify: Justify,
	align_content: Justify,
	align_items: Align,
	main_gap: f32,
	cross_gap: f32,
	/// 中身の幅と、決まっていれば高さ。
	inner: [Option<f32>; 2],
	/// 並べる前から高さが決まっているか。
	definite_height: bool,
	/// 高さが中身で決まるときの範囲。
	min_height: f32,
	max_height: f32,
}

/// 並べている途中の子。大きさは余白と枠線を含み、`margin` は含まない。
struct Child {
	item: Item,
	/// 配置中も要素と共有し、子の数だけスタイルを複製しない。
	style: Rc<Style>,
	/// 主軸の前と後ろ、交差軸の前と後ろ。`None` は `auto`。
	main_margin: [Option<f32>; 2],
	cross_margin: [Option<f32>; 2],
	align: Align,
	base: f32,
	/// 主軸の余白と枠線の合計。縮める量の重みには含めない。
	edges: f32,
	/// 大きさの指定から決めた `base` か。
	explicit: bool,
	min: Option<f32>,
	max: f32,
	main: f32,
	frozen: bool,
	/// 指定された交差軸の大きさ。
	fixed_cross: Option<f32>,
	/// 並べる前から決まっている高さ。
	height: Option<f32>,
	/// 高さと縦横比から決まる幅。
	ratio_width: Option<f32>,
	/// 同じ行にほかの子を置かない。
	alone: bool,
	/// 交差軸の最小と最大。
	cross_limits: (Option<f32>, Option<f32>),
	cross: f32,
	baseline: f32,
}

/// 折り返した1行。
struct Line {
	children: Range<usize>,
	cross: f32,
	baseline: f32,
}

/// 余白の合計を返す。`auto` は0とみなす。
pub(super) fn sum(margin: [Option<f32>; 2]) -> f32 {
	margin.into_iter().flatten().sum()
}

/// 最小と最大の範囲に収める。両方が矛盾するときは、CSSの仕様どおり最小を優先する。
pub(super) fn limit(size: f32, (min, max): (Option<f32>, Option<f32>)) -> f32 {
	size.min(max.unwrap_or(f32::INFINITY))
		.max(min.unwrap_or(0.0))
}

impl Child {
	/// 外側の余白も含む、主軸の大きさを返す。
	fn outer_main(&self) -> f32 {
		self.main + sum(self.main_margin)
	}

	/// 外側の余白も含む、交差軸の大きさを返す。
	fn outer_cross(&self) -> f32 {
		self.cross + sum(self.cross_margin)
	}

	/// 行の大きさに合わせて伸ばすかを返す。
	fn stretches(&self) -> bool {
		self.align == Align::Stretch
			&& self.fixed_cross.is_none()
			&& self.cross_margin.iter().all(Option::is_some)
	}

	/// 最小と最大の範囲に収める。
	fn clamp(&self, size: f32) -> f32 {
		size.min(self.max).max(self.min.unwrap_or(0.0))
	}
}

impl Flow {
	/// スタイルから作る。
	fn new(style: &LayoutStyle, rtl: bool, constraint: Constraint, edges: &Edges) -> Self {
		let row = style.is_row();
		let reverse = matches!(
			style.direction,
			Direction::RowReverse | Direction::ColumnReverse
		);
		let block = style.display == Display::Block;
		let width = (constraint.width - edges.x()).max(0.0);
		let height = constraint.height.map(|h| (h - edges.y()).max(0.0));
		let gap = |length: crate::css::value::Length, base: Option<f32>| match block {
			true => 0.0,
			false => length.resolve(base.unwrap_or(0.0)),
		};
		let (row_gap, column_gap) = (
			gap(style.row_gap, height),
			gap(style.column_gap, Some(width)),
		);

		Self {
			row,
			reverse: !block && reverse,
			rtl,
			block,
			lines: false,
			deferred: false,
			wrap: if block { Wrap::NoWrap } else { style.wrap },
			justify: if block {
				Justify::Start
			} else {
				style.justify_content.along(row, reverse, rtl)
			},
			align_content: (style.align_content).along(!row, style.wrap == Wrap::WrapReverse, rtl),
			align_items: if block {
				Align::Stretch
			} else {
				style.align_items
			},
			main_gap: if row { column_gap } else { row_gap },
			cross_gap: if row { row_gap } else { column_gap },
			inner: [Some(width), height],
			definite_height: height.is_some(),
			min_height: (constraint.min_height - edges.y()).max(0.0),
			max_height: (constraint.max_height - edges.y()).max(0.0),
		}
	}

	/// ブロックの子を、文章と同じように行に並べる指定にする。
	fn set_lines(&mut self, align: TextAlign) {
		self.row = true;
		self.lines = true;
		self.wrap = Wrap::Wrap;
		self.align_items = Align::Baseline;
		self.align_content = Justify::Start;
		self.justify = match align {
			TextAlign::Center => Justify::Center,
			TextAlign::End => Justify::End,
			_ => Justify::Start,
		};
	}

	/// 主軸の番号を返す。0は横、1は縦。
	fn main(&self) -> usize {
		usize::from(!self.row)
	}

	/// 中身の幅を返す。
	fn width(&self) -> f32 {
		self.inner[0].unwrap_or(0.0)
	}

	/// 子の、交差軸の揃え方を返す。
	/// 行に並べる箱は、`vertical-align` で決める。
	fn child_align(&self, style: &LayoutStyle, rtl: bool) -> Align {
		if self.lines {
			return match style.vertical_align {
				VerticalAlign::Top => Align::Start,
				VerticalAlign::Bottom => Align::End,
				_ => Align::Baseline,
			};
		}

		// ブロックの子には `align-self` が効かない。
		let own = style.align_self.filter(|_| !self.block);

		let align = own.unwrap_or(self.align_items);
		let turned = !self.row && rtl != self.rtl;

		match align.along(self.wrap == Wrap::WrapReverse, turned) {
			// 縦に並べる子の基線はそろえられないので、先頭に寄せる。
			Align::Baseline if !self.row => Align::Start,
			align => align,
		}
	}

	/// 主軸と交差軸の余白を、並べる向きの始まり、終わりの順に選ぶ。ブロックの中の `auto` は、ブロックの子の左右だけに効く。
	fn margins(&self, style: &LayoutStyle) -> [[Option<f32>; 2]; 2] {
		let side = |side: usize| style.margin[side].map(|length| length.resolve(self.width()));
		let (mut x, mut y) = ([side(3), side(1)], [side(0), side(2)]);

		if self.rtl {
			x.reverse();
		}

		if self.block {
			y = y.map(|margin| margin.or(Some(0.0)));

			if style.outer != Outer::Block {
				x = x.map(|margin| margin.or(Some(0.0)));
			}
		}

		let [mut main, mut cross] = if self.row { [x, y] } else { [y, x] };

		// 逆向きの軸は、置いた後に位置を裏返すので、余白も始まりと終わりを入れ替えておく。
		if self.reverse {
			main.reverse();
		}

		if self.wrap == Wrap::WrapReverse {
			cross.reverse();
		}

		[main, cross]
	}
}

impl Layouter<'_> {
	/// 子を並べ、自分の高さを返す。
	pub(super) fn flex(
		&mut self,
		id: NodeId,
		style: &Style,
		constraint: Constraint,
		edges: &Edges,
	) -> Output {
		let mut flow = Flow::new(&style.layout, style.text.rtl, constraint, edges);

		if flow.block && self.has_inline_box(id) {
			flow.set_lines(style.text.align);
		}

		let mut children = self.prepare(id, &flow);
		let mut lines = break_lines(&children, &flow);

		if !flow.row && flow.inner[1].is_none() {
			let longest = (lines.iter())
				.map(|line| line_length(&children[line.children.clone()], flow.main_gap))
				.fold(0.0, f32::max);

			flow.inner[1] = Some(longest.clamp(flow.min_height, flow.max_height));
		}

		let main = flow.inner[flow.main()].unwrap_or(0.0);

		for line in &lines {
			if flow.block {
				continue;
			}

			self.resolve_minimums(id, &mut children[line.children.clone()], &flow, main);
			resolve_flexible(&mut children[line.children.clone()], main, flow.main_gap);
		}

		self.measure_cross(id, &mut children, &flow);
		size_lines(&children, &mut lines, &mut flow);
		let extent = self.position(id, &children, &lines, &flow, edges);

		let height = (constraint.height)
			.unwrap_or(flow.inner[1].unwrap_or(0.0) + edges.y())
			.clamp(constraint.min_height, constraint.max_height);

		self.node(id).layout.flow = extent;
		let baseline = lines.first().map_or(height, |line| {
			let first = &children[line.children.start];
			let top = if flow.row {
				line.baseline
			} else {
				first.baseline
			};

			edges.side(0) + top
		});

		Output { height, baseline }
	}

	/// 行に並べる箱の子があるかを返す。
	pub(super) fn has_inline_box(&mut self, id: NodeId) -> bool {
		self.items(id).iter().any(|item| match item {
			Item::Node(child) => {
				let layout = &self.tree.nodes[child].style.layout;

				layout.outer != Outer::Block && !layout.is_out_of_flow()
			}
			Item::Run(_) => false,
		})
	}

	/// 並びに入る子の、伸び縮みする前の大きさを求める。
	fn prepare(&mut self, id: NodeId, flow: &Flow) -> Vec<Child> {
		let items = self.items(id);
		let mut children = Vec::with_capacity(items.len());

		for item in items.iter() {
			let (style, ratio, rtl) = match item {
				Item::Node(child) => {
					let style = self.style(*child);

					if style.layout.is_out_of_flow() {
						continue;
					}

					let ratio = self.aspect_ratio(*child, &style);
					let rtl = style.text.rtl;

					(style, ratio, rtl)
				}
				// 段落は、`min-width: auto` の要素と同じに扱う。
				Item::Run(_) => (Style::initial(), None, flow.rtl),
			};

			children.push(self.prepare_child(id, *item, (style, ratio, rtl), flow));
		}

		// ブロックには `order` が効かない。すでに順番通りなら安定ソートの作業領域も不要。
		if !flow.block && !children.is_sorted_by_key(|child| child.style.layout.order) {
			children.sort_by_key(|child| child.style.layout.order);
		}

		children
	}

	/// 1つの子を用意する。
	fn prepare_child(
		&mut self,
		id: NodeId,
		item: Item,
		(shared, ratio, rtl): (Rc<Style>, Option<f32>, bool),
		flow: &Flow,
	) -> Child {
		let style = &shared.layout;
		let [main_margin, cross_margin] = flow.margins(style);
		let edges = Edges::new(style, flow.width());
		let edges = [edges.x(), edges.y()];
		let size = |length, axis: usize| {
			outer_size(length, flow.inner[axis], style.border_box, edges[axis])
		};
		let sizes = [size(style.width, 0), size(style.height, 1)];
		let limits = [
			(size(style.min_width, 0), size(style.max_width, 0)),
			(size(style.min_height, 1), size(style.max_height, 1)),
		];
		let (main, cross) = (flow.main(), 1 - flow.main());
		let fixed_cross = sizes[cross].map(|size| limit(size, limits[cross]));
		let align = flow.child_align(style, rtl);
		// 親の高さが決まっていて、いっぱいに伸びる子の高さは、先に決まる。
		let stretched = (flow.row && flow.wrap == Wrap::NoWrap && align == Align::Stretch)
			.then(|| {
				let [Some(before), Some(after)] = cross_margin else {
					return None;
				};

				Some(limit(flow.inner[cross]? - before - after, limits[cross]))
			})
			.flatten();
		// 高さが決まらない親では、割合の `flex-basis` は `height` も使わず中身に合わせる。
		let content_basis =
			style.basis.is_some() && style.basis_percent && flow.inner[main].is_none();
		let specified = match (flow.block, style.basis) {
			(false, Some(_)) if content_basis => None,
			(false, Some(basis)) => size(Some(basis), main),
			_ => sizes[main],
		};
		// 縦に並べる子の高さは、幅が決まった後に `place` が縦横比から求める。
		let height = if flow.row {
			fixed_cross.or(stretched)
		} else {
			sizes[main].map(|size| limit(size, limits[main]))
		};
		let ratio_width = height.zip(ratio).map(|(height, ratio)| {
			let width = ratio_width(style, ratio, height, edges);

			self.at_least_content(id, item, style, width)
		});
		let explicit = specified.or(ratio_width.filter(|_| flow.row));
		let mut child = Child {
			item,
			main_margin,
			cross_margin,
			align,
			base: explicit.unwrap_or(0.0),
			edges: edges[main],
			explicit: explicit.is_some(),
			min: match style.scrolls() {
				true => Some(limits[main].0.unwrap_or(0.0)),
				false => limits[main].0,
			},
			max: limits[main].1.unwrap_or(f32::INFINITY),
			main: 0.0,
			frozen: false,
			fixed_cross,
			height,
			ratio_width,
			cross_limits: limits[cross],
			cross: fixed_cross.unwrap_or(0.0),
			baseline: 0.0,
			alone: flow.lines && matches!(item, Item::Node(_)) && style.outer == Outer::Block,
			style: shared,
		};

		if !flow.row {
			child.cross = self.column_width(id, &child, flow);
		}

		if explicit.is_none() && !flow.deferred {
			child.base = match flow.lines {
				true => {
					let available = (flow.width() - sum(child.main_margin)).max(0.0);

					match child.alone {
						true => available,
						false => self.fit_width(id, child.item, available, child.height),
					}
				}
				false => self.content_main(id, &child, flow),
			};
		}

		// 小さい `flex-basis` でも、中身より小さくはしない。
		if child.style.layout.basis.is_some() && child.min.is_none() && !flow.block {
			child.min = Some(self.automatic_minimum(id, &child, flow, sizes[main]));
		}

		child.main = child.clamp(child.base);
		child
	}

	/// 縦に並べる子の幅を決める。
	fn column_width(&mut self, id: NodeId, child: &Child, flow: &Flow) -> f32 {
		if let Some(width) = child.fixed_cross {
			return width;
		}

		let available = (flow.width() - sum(child.cross_margin)).max(0.0);
		// ブロックの子は、左右の余白が `auto` でも親の幅に広がる。中身の大きさを持つ部品は除く。
		let fills = match child.item {
			Item::Node(node) if flow.block && !self.has_own_width(node) => {
				if let Some(width) = child.ratio_width {
					return limit(width, child.cross_limits);
				}

				true
			}
			_ => false,
		};
		let width = match fills || (child.stretches() && flow.wrap == Wrap::NoWrap) {
			true => available,
			false => match child.ratio_width {
				Some(width) => width,
				None => self.fit_width(id, child.item, available, child.height),
			},
		};

		limit(width, child.cross_limits)
	}

	/// ブロックとして置いても、自分の幅を保つ部品かを返す。
	fn has_own_width(&self, id: NodeId) -> bool {
		let tag = self.tree.nodes[&id].tag();

		self.is_image(id) || matches!(tag, "button" | "input" | "textarea")
	}

	/// 中身で決まる主軸の大きさを返す。
	fn content_main(&mut self, id: NodeId, child: &Child, flow: &Flow) -> f32 {
		match flow.row {
			true => self.item_width(id, child.item, Fit::Max, child.height),
			false => {
				self.child_height(id, child, child.cross, None, flow, Pass::Measure)
					.height
			}
		}
	}

	/// `min-width: auto` と `min-height: auto` の大きさを返す。
	fn automatic_minimum(
		&mut self,
		id: NodeId,
		child: &Child,
		flow: &Flow,
		specified: Option<f32>,
	) -> f32 {
		let content = match flow.row {
			// 高さから縦横比で決まる幅は、中身の幅として扱う。画像は元の大きさまで縮められる。
			true if child.ratio_width.is_some() && child.style.layout.aspect_ratio.is_some() => {
				child.ratio_width.unwrap_or(0.0)
			}
			true => self.item_width(id, child.item, Fit::Min, child.height),
			false => self.content_main(id, child, flow),
		};

		content
			.min(specified.unwrap_or(f32::INFINITY))
			.min(child.max)
	}

	/// 縮める必要があるときだけ、まだ決めていない最小の大きさを求める。
	fn resolve_minimums(&mut self, id: NodeId, line: &mut [Child], flow: &Flow, inner: f32) {
		if line_length(line, flow.main_gap) <= inner {
			return;
		}

		for child in line {
			if child.min.is_none() {
				let specified = child.explicit.then_some(child.base);

				child.min = Some(self.automatic_minimum(id, child, flow, specified));
			}
		}
	}

	/// 幅を決めた子の高さを返す。
	fn child_height(
		&mut self,
		id: NodeId,
		child: &Child,
		width: f32,
		height: Option<f32>,
		flow: &Flow,
		pass: Pass,
	) -> Output {
		self.item_height(
			id,
			child.item,
			&child.style.layout,
			(width, height),
			flow.inner,
			pass,
		)
	}

	/// 大きさを決めた子の高さと基線を返す。`inner` は、割合の基準になる幅と高さ。
	pub(super) fn item_height(
		&mut self,
		id: NodeId,
		item: Item,
		style: &LayoutStyle,
		(width, height): (f32, Option<f32>),
		inner: [Option<f32>; 2],
		pass: Pass,
	) -> Output {
		match item {
			Item::Node(node) => {
				let constraint = Constraint {
					natural: pass == Pass::Natural,
					..self.constraint(style, width, height, inner)
				};

				match pass {
					Pass::Place => self.place(node, constraint),
					Pass::Measure | Pass::Natural => self.measure(node, constraint),
				}
			}
			Item::Run(index) => {
				let node = self.tree.nodes.get_mut(&id).expect("配置中の要素は残る");
				let run = &mut node.layout.runs[index];
				let layout = run.layout(self.text, Some(width));
				let output = Output {
					height: layout.size().height,
					baseline: layout.baseline(),
				};

				if pass == Pass::Place {
					run.shown = Some(layout);
				}

				output
			}
		}
	}

	/// 主軸の大きさが決まった子の、交差軸の大きさを求める。
	fn measure_cross(&mut self, id: NodeId, children: &mut [Child], flow: &Flow) {
		for child in children {
			let (width, height) = match flow.row {
				true => (child.main, child.fixed_cross),
				false => {
					let height = self.definite_height(child, flow);

					if height.is_some() {
						child.cross = self.width_from_height(id, child, flow);
					}

					(child.cross, height)
				}
			};
			let output = self.child_height(id, child, width, height, flow, Pass::Measure);

			child.baseline = output.baseline;

			if flow.row {
				child.cross = output.height;
			}

			if flow.lines {
				child.baseline = self.raised_baseline(id, child);
			}

			// 裏返した向きでは、下端からの距離で基線をそろえる。
			if flow.row && flow.wrap == Wrap::WrapReverse {
				child.baseline = child.cross - child.baseline;
			}
		}
	}

	/// 行に並べる箱の、行の基線にそろえる位置を、`vertical-align` に合わせて上端からの距離で返す。
	fn raised_baseline(&mut self, id: NodeId, child: &Child) -> f32 {
		let font = self.style(id).text.scaled_font();
		let above = child.cross_margin[0].unwrap_or(0.0);

		match child.style.layout.vertical_align {
			VerticalAlign::Baseline | VerticalAlign::Top | VerticalAlign::Bottom => child.baseline,
			VerticalAlign::Sub => child.baseline - font.size * SUB_SHIFT,
			VerticalAlign::Super => child.baseline + font.size * SUPER_SHIFT,
			VerticalAlign::Raise(length) => {
				let line = match (child.item, length.has_percent()) {
					(Item::Node(node), true) => {
						let style = self.style(node);

						self.line_height(&style)
					}
					_ => 0.0,
				};

				child.baseline + length.resolve(line)
			}
			// 小文字の高さは、文字の大きさの半分とみなす。
			VerticalAlign::Middle => (child.outer_cross() + font.size * 0.5) / 2.0 - above,
			align @ (VerticalAlign::TextTop | VerticalAlign::TextBottom) => {
				let mut style = (*self.style(id)).clone();

				style.text.font.line_height = None;

				let paragraph = crate::edit::paragraph("x", &style, false);
				let layout = self.text.layout(&paragraph, None);
				let (ascent, height) = (layout.baseline(), layout.size().height);

				match align {
					VerticalAlign::TextTop => ascent - above,
					_ => child.outer_cross() - (height - ascent) - above,
				}
			}
		}
	}

	/// 縦に並べる子の高さが、中身の高さと違うか、子孫の割合の基準になるときだけ返す。
	fn definite_height(&mut self, child: &Child, flow: &Flow) -> Option<f32> {
		let definite = child.explicit
			|| child.main != child.base
			|| (flow.definite_height && !flow.block && self.uses_height(child.item));

		definite.then_some(child.main)
	}

	/// 決まった高さを、割合の高さや縦横比の基準に使う子孫を持つかを返す。
	pub(super) fn uses_height(&mut self, item: Item) -> bool {
		let Item::Node(id) = item else {
			return false;
		};

		if let Some(known) = self.tree.nodes[&id].layout.cache.uses_height {
			return known;
		}

		let is_row = self.style(id).layout.is_row();
		let found = self.items(id).iter().any(|item| {
			let Item::Node(child) = item else {
				return false;
			};
			let style = self.style(*child);
			let layout = &style.layout;
			let heights = [layout.height, layout.min_height, layout.max_height];
			let from_ratio = is_row
				&& layout.width.is_none()
				&& layout.height.is_none()
				&& self.aspect_ratio(*child, &style).is_some();

			layout.basis_percent
				|| from_ratio
				|| heights.iter().flatten().any(|height| height.has_percent())
				|| self.uses_height(*item)
		});

		self.node(id).layout.cache.uses_height = Some(found);
		found
	}

	/// 伸び縮みで高さが決まった、縦に並べる子の幅を返す。幅の指定がなければ縦横比を保ち、
	/// 縦横比もなければ、決まった高さを使う子孫に合わせる。
	fn width_from_height(&mut self, id: NodeId, child: &Child, flow: &Flow) -> f32 {
		let Item::Node(node) = child.item else {
			return child.cross;
		};

		if child.fixed_cross.is_some()
			|| flow.block
			|| self.is_image(node)
			|| (child.stretches() && flow.wrap == Wrap::NoWrap)
		{
			return child.cross;
		}

		let Some(ratio) = child.style.layout.aspect_ratio else {
			let available = (flow.width() - sum(child.cross_margin)).max(0.0);
			let width = self.fit_width(id, child.item, available, Some(child.main));

			return limit(width, child.cross_limits);
		};
		let edges = Edges::new(&child.style.layout, flow.width());
		let sides = [edges.x(), edges.y()];
		let width = ratio_width(&child.style.layout, ratio, child.main, sides);
		let width = self.at_least_content(id, child.item, &child.style.layout, width);

		limit(width, child.cross_limits)
	}

	/// 子の位置を決め、子の余白まで含めた範囲を返す。
	fn position(
		&mut self,
		id: NodeId,
		children: &[Child],
		lines: &[Line],
		flow: &Flow,
		edges: &Edges,
	) -> Bounds {
		let origin = [edges.side(3), edges.side(0)];
		let inner_main = flow.inner[flow.main()].unwrap_or(0.0);
		let inner_cross = flow.inner[1 - flow.main()].unwrap_or(0.0);
		let used = lines.iter().map(|line| line.cross).sum::<f32>()
			+ flow.cross_gap * lines.len().saturating_sub(1) as f32;
		let (mut cross, between) = distribute(flow.align_content, inner_cross - used, lines.len());

		if flow.wrap == Wrap::NoWrap {
			cross = 0.0;
		}

		let mut extent = Bounds {
			left: origin[0],
			top: origin[1],
			right: origin[0],
			bottom: origin[1],
		};

		for line in lines {
			let members = &children[line.children.clone()];
			let mut free = inner_main - line_length(members, flow.main_gap);
			let autos = members.iter().flat_map(|c| c.main_margin);
			let autos = autos.filter(Option::is_none).count();
			let auto = if autos > 0 {
				free.max(0.0) / autos as f32
			} else {
				0.0
			};

			if autos > 0 {
				free = free.min(0.0);
			}

			let (mut main, spacing) = distribute(flow.justify, free, members.len());

			// 逆向きに並べてあふれたときの均等な配置は、向きに関係なく左上にそろえる。
			if flow.reverse
				&& free < 0.0
				&& matches!(flow.justify, Justify::Around | Justify::Evenly)
			{
				main = free;
			}

			for child in members {
				main += child.main_margin[0].unwrap_or(auto);
				let (offset, size) = self.align_child(child, line);
				let mut at = [main, cross + offset];

				if flow.reverse {
					at[0] = inner_main - main - child.main;
				}

				if flow.wrap == Wrap::WrapReverse {
					at[1] = inner_cross - at[1] - size;
				}

				let mut size = [child.main, size];

				if !flow.row {
					at.reverse();
					size.reverse();
				}

				let rect = Rect::new(origin[0] + at[0], origin[1] + at[1], size[0], size[1]);
				let reach = self.finish_child(id, child, rect, flow);

				extent = extent.union(reach);
				main += child.main + child.main_margin[1].unwrap_or(auto) + flow.main_gap + spacing;
			}

			cross += line.cross + flow.cross_gap + between;
		}

		extent
	}

	/// 行の中での、交差軸の位置と大きさを返す。
	fn align_child(&self, child: &Child, line: &Line) -> (f32, f32) {
		let size = match child.stretches() {
			true => limit(line.cross - sum(child.cross_margin), child.cross_limits),
			false => child.cross,
		};
		let free = line.cross - size - sum(child.cross_margin);
		let [before, after] = child.cross_margin;
		let start = before.unwrap_or(0.0);
		let offset = match (before, after) {
			(None, None) => free.max(0.0) / 2.0,
			(None, Some(_)) => free.max(0.0),
			(Some(_), None) => start,
			_ => match child.align {
				Align::Center => start + free / 2.0,
				Align::End | Align::FlexEnd | Align::SelfEnd | Align::Right => start + free,
				Align::Start
				| Align::FlexStart
				| Align::SelfStart
				| Align::Left
				| Align::Stretch => start,
				Align::Baseline => line.baseline - child.baseline,
			},
		};

		(offset, size)
	}

	/// 決まった大きさで子の中身を配置し、余白まで含めた範囲を返す。
	fn finish_child(&mut self, id: NodeId, child: &Child, rect: Rect, flow: &Flow) -> Bounds {
		let height = match flow.row {
			true if child.stretches() => Some(rect.height),
			true => child.fixed_cross,
			false => self.definite_height(child, flow),
		};

		self.finish_item(
			id,
			child.item,
			&child.style.layout,
			(rect, height),
			flow.inner,
		)
	}

	/// `rect` の位置に子を置き、余白まで含めた範囲を返す。`position: relative` のずれは含めない。`height` は、中身に合わせるなら `None`。
	pub(super) fn finish_item(
		&mut self,
		id: NodeId,
		item: Item,
		style: &LayoutStyle,
		(mut rect, height): (Rect, Option<f32>),
		inner: [Option<f32>; 2],
	) -> Bounds {
		let output = self.item_height(id, item, style, (rect.width, height), inner, Pass::Place);

		if matches!(item, Item::Node(_)) {
			rect.height = output.height;
		}

		self.settle_item(id, item, style, rect, inner)
	}

	/// 中身を配置し終えた子の位置を決め、余白まで含めた範囲を返す。
	fn settle_item(
		&mut self,
		id: NodeId,
		item: Item,
		style: &LayoutStyle,
		mut rect: Rect,
		inner: [Option<f32>; 2],
	) -> Bounds {
		let margin = |side: usize| {
			style.margin[side].map_or(0.0, |margin| margin.resolve(inner[0].unwrap_or(0.0)))
		};
		let (left, right) = match self.tree.nodes[&id].style.text.rtl {
			true => (margin(1), margin(3)),
			false => (margin(3), margin(1)),
		};
		let reach = Bounds {
			left: rect.x - left,
			top: rect.y - margin(0),
			right: rect.right() + right,
			bottom: rect.bottom() + margin(2),
		};

		match item {
			Item::Run(index) => self.node(id).layout.runs[index].rect = rect,
			Item::Node(node) => {
				(rect.x, rect.y) = relative_offset(style, rect, inner);
				self.node(node).layout.rect = rect;
			}
		}

		reach
	}
}

/// `position: relative` でずらした位置を返す。
fn relative_offset(style: &LayoutStyle, rect: Rect, inner: [Option<f32>; 2]) -> (f32, f32) {
	if style.position != crate::css::style::Position::Relative {
		return (rect.x, rect.y);
	}

	let shift = |start: usize, end: usize, axis: usize| {
		let at = |side: usize| style.inset[side]?.resolve_maybe(inner[axis]);

		at(start).or_else(|| Some(-at(end)?)).unwrap_or(0.0)
	};

	(rect.x + shift(3, 1, 0), rect.y + shift(0, 2, 1))
}

/// 子を行に分ける。
fn break_lines(children: &[Child], flow: &Flow) -> Vec<Line> {
	let new = |children| Line {
		children,
		cross: 0.0,
		baseline: 0.0,
	};

	if children.is_empty() {
		return Vec::new();
	}

	let (Some(inner), true) = (flow.inner[flow.main()], flow.wrap != Wrap::NoWrap) else {
		return vec![new(0..children.len())];
	};
	let mut lines = Vec::new();
	let mut start = 0;
	let mut length = 0.0;

	for (index, child) in children.iter().enumerate() {
		let next = child.outer_main();
		let broken = child.alone || (index > start && children[index - 1].alone);

		if index > start && (broken || length + flow.main_gap + next > inner + 0.01) {
			lines.push(new(start..index));
			start = index;
			length = next;
		} else {
			length += next + if index > start { flow.main_gap } else { 0.0 };
		}
	}

	lines.push(new(start..children.len()));
	lines
}

/// 間隔も含めた行の長さを返す。
fn line_length(line: &[Child], gap: f32) -> f32 {
	line.iter().map(Child::outer_main).sum::<f32>() + gap * line.len().saturating_sub(1) as f32
}

/// 余った長さを `flex-grow` で、足りない長さを `flex-shrink` で分ける。
fn resolve_flexible(line: &mut [Child], inner: f32, gap: f32) {
	let growing = line_length(line, gap) < inner;
	// 伸び縮みしない子を除いた、最初の余り。
	let mut initial = None;
	let factor = |child: &Child| match growing {
		true => child.style.layout.grow,
		false => child.style.layout.shrink * (child.base - child.edges).max(0.0),
	};

	for child in line.iter_mut() {
		let hypothetical = child.clamp(child.base);

		child.main = hypothetical;
		child.frozen = factor(child) == 0.0
			|| (growing && child.base > hypothetical)
			|| (!growing && child.base < hypothetical);
	}

	while line.iter().any(|child| !child.frozen) {
		let used: f32 = line
			.iter()
			.map(|child| {
				sum(child.main_margin) + if child.frozen { child.main } else { child.base }
			})
			.sum();
		let mut free = inner - used - gap * (line.len() - 1) as f32;
		let active = line.iter().filter(|child| !child.frozen);
		let total: f32 = active.clone().map(factor).sum();
		let weights: f32 = active
			.map(|child| {
				if growing {
					child.style.layout.grow
				} else {
					child.style.layout.shrink
				}
			})
			.sum();

		// 係数の合計が1未満なら、最初の余りのうち、その割合までを分ける。
		let part = *initial.get_or_insert(free) * weights;

		if weights < 1.0 && part.abs() < free.abs() {
			free = part;
		}

		let mut violation = 0.0;

		for child in line.iter_mut().filter(|child| !child.frozen) {
			let target = child.base + free * factor(child) / total;

			child.main = child.clamp(target);
			violation += child.main - target;
		}

		for child in line.iter_mut().filter(|child| !child.frozen) {
			let (min, max) = (child.min.unwrap_or(0.0), child.max);

			child.frozen = match violation {
				v if v > 0.001 => child.main <= min,
				v if v < -0.001 => child.main >= max,
				_ => true,
			};
		}
	}
}

/// 行の交差軸の大きさと、全体の高さを決める。
fn size_lines(children: &[Child], lines: &mut [Line], flow: &mut Flow) {
	for line in lines.iter_mut() {
		let members = &children[line.children.clone()];
		let aligned = |child: &&Child| flow.row && child.align == Align::Baseline;
		let above = |child: &Child| child.cross_margin[0].unwrap_or(0.0) + child.baseline;
		let ascent = members
			.iter()
			.filter(aligned)
			.map(above)
			.fold(0.0, f32::max);
		let below = |child: &Child| child.outer_cross() - above(child);
		let descent = members
			.iter()
			.filter(aligned)
			.map(below)
			.fold(0.0, f32::max);

		line.baseline = match ascent > 0.0 {
			true => ascent,
			false => members.first().map_or(0.0, above),
		};
		line.cross = (members.iter().map(Child::outer_cross)).fold(ascent + descent, f32::max);
	}

	let gaps = flow.cross_gap * lines.len().saturating_sub(1) as f32;

	if flow.row && flow.inner[1].is_none() {
		let total = lines.iter().map(|line| line.cross).sum::<f32>() + gaps;

		flow.inner[1] = Some(total.clamp(flow.min_height, flow.max_height));
	}

	let inner = flow.inner[1 - flow.main()].unwrap_or(0.0);

	match lines {
		[line] if flow.wrap == Wrap::NoWrap => line.cross = inner,
		lines if flow.align_content == Justify::Stretch => {
			let total: f32 = lines.iter().map(|line| line.cross).sum();
			let extra = (inner - total - gaps).max(0.0) / lines.len().max(1) as f32;

			lines.iter_mut().for_each(|line| line.cross += extra);
		}
		_ => {}
	}
}

/// 余った長さを配り、最初の位置と、間に加える長さを返す。
pub(super) fn distribute(justify: Justify, free: f32, count: usize) -> (f32, f32) {
	let count = count as f32;
	// 収まらないときは、間隔を空ける指定を使わない。
	let spread = free.max(0.0);

	match justify {
		Justify::Start | Justify::Left | Justify::FlexStart | Justify::Stretch => (0.0, 0.0),
		Justify::End | Justify::Right | Justify::FlexEnd => (free, 0.0),
		Justify::Center => (free / 2.0, 0.0),
		Justify::Between if count > 1.0 => (0.0, spread / (count - 1.0)),
		Justify::Between => (0.0, 0.0),
		Justify::Around => (spread / count / 2.0, spread / count),
		Justify::Evenly => (spread / (count + 1.0), spread / (count + 1.0)),
	}
}
