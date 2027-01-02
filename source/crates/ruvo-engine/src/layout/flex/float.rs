//! 浮動要素(`float`)と、その横に回り込む文章やブロックの配置。
//!
//! 浮動要素の位置は、回り込みを共有する範囲(ブロック整形文脈)の一番外側の要素から測る。範囲の中の
//! ブロックは、上から順に1回だけ置き、先に置いた浮動要素を避ける。浮動要素のない範囲は、ここを
//! 通らずに `flex` が並べる。
//!
//! 横の位置は、ほかの並べ方と同じように読み始める側から決め、後で `mirror` が左右を裏返す。
//! 浮動要素の範囲だけは、書く向きの違うブロックでも共有できるように、裏返した後の位置で持つ。

use std::rc::Rc;

use ruvo_platform::{Exclusion, LineBand, NodeId, Rect, TextLayout, TextPosition, next_opening};

use super::{Child, Flow, Line, distribute, limit, size_lines, sum};
use crate::css::style::{Clear, Display, Float, Outer, Style};
use crate::layout::{Constraint, Edges, Item, Layouter, Output, Pass, ratio_size};
use crate::overflow::Bounds;

/// 計算の誤差で、収まるはずの箱を下へ送らないようにする。
const TOLERANCE: f32 = 0.01;

/// 置き終えた浮動要素の、外側の余白まで含む範囲。
struct Area {
	is_left: bool,
	left: f32,
	right: f32,
	top: f32,
	bottom: f32,
}

/// 回り込みを共有する範囲の浮動要素。
#[derive(Default)]
struct Floats {
	areas: Vec<Area>,
	/// 最後に置いた浮動要素の上端。後の浮動要素は、これより上に置かない。
	last_top: f32,
}

/// 回り込みを共有する範囲から見た、並べているブロックの位置。
#[derive(Clone, Copy)]
struct Frame {
	/// 中身の左端と右端。
	left: f32,
	right: f32,
	/// 枠の上端。
	top: f32,
	/// 自分の枠から見た、中身の始まりの横の位置。
	start: f32,
	rtl: bool,
}

/// 1つのブロックを上から並べている途中の状態。縦の位置は、自分の枠の上端から測る。
struct Pen<'a> {
	floats: &'a mut Floats,
	frame: Frame,
	flow: Flow,
	y: f32,
	extent: Bounds,
	baseline: Option<f32>,
}

/// 大きさを決めた浮動要素。
struct SizedFloat {
	item: Item,
	child: Child,
	width: f32,
	height: f32,
}

impl Floats {
	/// 指定した側の浮動要素の、最も低い下端を返す。なければ負の無限大。
	fn bottom(&self, clear: Clear) -> f32 {
		let is_cleared = |area: &&Area| match clear {
			Clear::None => false,
			Clear::Left => area.is_left,
			Clear::Right => !area.is_left,
			Clear::Both => true,
		};

		(self.areas.iter().filter(is_cleared))
			.map(|area| area.bottom)
			.fold(f32::NEG_INFINITY, f32::max)
	}

	/// `top` より下まで続く浮動要素があるかを返す。
	fn reaches(&self, top: f32) -> bool {
		self.bottom(Clear::Both) > top + TOLERANCE
	}

	/// ブロックの中身の幅に食い込む範囲を返す。縦の位置は、ブロックの枠の `y` から測る。
	/// `visual` なら左右は見た目の向き、そうでなければ左を読み始める側とする。
	fn exclusions(&self, frame: &Frame, y: f32, visual: bool) -> Vec<Exclusion> {
		let origin = frame.top + y;
		let crosses = |area: &&Area| {
			area.bottom > origin + TOLERANCE && area.left < frame.right && area.right > frame.left
		};

		(self.areas.iter().filter(crosses))
			.map(|area| {
				let (mut left, mut right) = match area.is_left {
					true => (area.right - frame.left, 0.0),
					false => (0.0, frame.right - area.left),
				};

				if frame.rtl && !visual {
					std::mem::swap(&mut left, &mut right);
				}

				Exclusion {
					top: area.top - origin,
					bottom: area.bottom - origin,
					left,
					right,
				}
			})
			.collect()
	}
}

impl Frame {
	/// 枠の左上と幅から作る。
	fn new(left: f32, top: f32, width: f32, edges: &Edges, rtl: bool) -> Self {
		Self {
			left: left + edges.side(3),
			right: left + width - edges.side(1),
			top,
			start: edges.side(3),
			rtl,
		}
	}

	/// 中身の始まりから `at` 離れた、幅 `width` の箱の左端を返す。
	fn visual(&self, at: f32, width: f32) -> f32 {
		match self.rtl {
			true => self.right - at - width,
			false => self.left + at,
		}
	}
}

impl Pen<'_> {
	/// 上端が `top` で高さが `height` の行に使える範囲と、避ける範囲を返す。
	fn band(&self, top: f32, height: f32) -> (LineBand, Vec<Exclusion>) {
		let exclusions = self.floats.exclusions(&self.frame, top, false);

		(
			LineBand::new(&exclusions, self.flow.width(), 0.0, height),
			exclusions,
		)
	}

	/// `clear` で下げる位置を返す。
	fn cleared(&self, clear: Clear) -> f32 {
		self.floats.bottom(clear) - self.frame.top
	}
}

impl SizedFloat {
	/// 外側の余白も含む幅を返す。
	fn outer_width(&self) -> f32 {
		self.width + sum(self.child.cross_margin)
	}

	/// 外側の余白も含む高さを返す。
	fn outer_height(&self) -> f32 {
		self.height + sum(self.child.main_margin)
	}
}

impl Layouter<'_> {
	/// 回り込みを共有する範囲の中に、浮動要素があるかを返す。
	pub(in crate::layout) fn holds_float(&mut self, id: NodeId) -> bool {
		if !self.tree.uses_floats || self.tree.nodes[&id].style.layout.display != Display::Block {
			return false;
		}

		if let Some(known) = self.sizes(id).holds_float {
			return known;
		}

		let found = self.items(id).iter().any(|item| {
			let Item::Node(child) = *item else {
				return false;
			};
			let layout = &self.tree.nodes[&child].style.layout;

			layout.is_float() || (!self.is_flow_root(child) && self.holds_float(child))
		});

		self.sizes(id).holds_float = Some(found);
		found
	}

	/// 外側の浮動要素が中身に影響せず、全体でその横に並ぶ要素かを返す。
	pub(in crate::layout) fn is_flow_root(&self, id: NodeId) -> bool {
		let node = &self.tree.nodes[&id];

		node.style.layout.isolates_floats()
			|| self.has_own_width(id)
			|| matches!(node.tag(), "canvas" | "video" | "native")
	}

	/// 浮動要素のある範囲の、一番外側の要素を並べる。高さは、浮動要素の下端まで含める。
	pub(in crate::layout) fn float_root(
		&mut self,
		id: NodeId,
		style: &Style,
		constraint: Constraint,
		edges: &Edges,
	) -> Output {
		let mut floats = Floats::default();
		let frame = Frame::new(0.0, 0.0, constraint.width, edges, style.text.rtl);

		self.float_block(id, style, constraint, edges, (&mut floats, frame, true))
	}

	/// ブロックの子を上から順に置く。`contains` なら、浮動要素の下端まで高さに含める。
	fn float_block(
		&mut self,
		id: NodeId,
		style: &Style,
		constraint: Constraint,
		edges: &Edges,
		(floats, frame, contains): (&mut Floats, Frame, bool),
	) -> Output {
		let flow = Flow::new(&style.layout, style.text.rtl, constraint, edges);
		let mut lines = flow;
		let start = edges.side(0);
		let mut pen = Pen {
			floats,
			frame,
			flow: Flow {
				deferred: true,
				..flow
			},
			y: start,
			extent: Bounds {
				left: edges.side(3),
				top: start,
				right: edges.side(3),
				bottom: start,
			},
			baseline: None,
		};
		let items = self.items(id);
		// 続けて行に並べる段落と箱。
		let mut group = Vec::new();

		lines.set_lines(style.text.align);

		for item in items.iter() {
			let Item::Node(child) = *item else {
				group.push(*item);
				continue;
			};
			let layout = &self.tree.nodes[&child].style.layout;

			if layout.is_out_of_flow() {
				continue;
			}

			if layout.is_float() || layout.outer != Outer::Block {
				group.push(*item);
				continue;
			}

			self.float_lines(id, &std::mem::take(&mut group), &lines, &mut pen);
			self.float_child(id, *item, child, &mut pen);
		}

		self.float_lines(id, &group, &lines, &mut pen);

		let mut bottom = pen.y;

		if contains {
			bottom = bottom.max(pen.floats.bottom(Clear::Both) - frame.top);
		}

		let height = (constraint.height)
			.unwrap_or(bottom.max(start) + edges.side(2))
			.clamp(constraint.min_height, constraint.max_height);
		let baseline = pen.baseline.unwrap_or(height);

		self.node(id).layout.flow = pen.extent;
		Output { height, baseline }
	}

	/// 子の指定を読み、位置によらない大きさを決める。
	fn float_item(&mut self, id: NodeId, item: Item, flow: &Flow) -> Child {
		let (style, ratio, rtl) = match item {
			Item::Node(child) => {
				let style = self.style(child);
				let ratio = self.aspect_ratio(child, &style);
				let rtl = style.text.rtl;

				(style, ratio, rtl)
			}
			Item::Run(_) => (Style::initial(), None, flow.rtl),
		};

		self.prepare_child(id, item, (style, ratio, rtl), flow)
	}

	/// 浮動要素の大きさを決める。幅の指定がなければ、中身に合わせる。
	fn size_float(&mut self, id: NodeId, item: Item, flow: &Flow) -> SizedFloat {
		let child = self.float_item(id, item, flow);
		let available = (flow.width() - sum(child.cross_margin)).max(0.0);
		let width = child
			.fixed_cross
			.or(child.ratio_width)
			.unwrap_or_else(|| self.fit_width(id, item, available, child.height));
		let width = limit(width, child.cross_limits);
		let output = self.child_height(id, &child, width, child.height, flow, Pass::Measure);

		SizedFloat {
			item,
			child,
			width,
			height: output.height,
		}
	}

	/// 浮動要素を、`top` より上に出ない一番高い所の端に置く。
	fn settle_float(&mut self, id: NodeId, float: &SizedFloat, top: f32, pen: &mut Pen<'_>) {
		let style = &float.child.style.layout;
		let is_left = style.float == Float::Left;
		let (width, height) = (float.outer_width(), float.outer_height());
		let mut top = top
			.max(pen.floats.last_top - pen.frame.top)
			.max(pen.cleared(style.clear));
		let band = loop {
			let (band, exclusions) = pen.band(top, 0.0);

			if band.fits(width) || !band.is_limited(pen.flow.width()) {
				break band;
			}

			match next_opening(&exclusions, 0.0) {
				Some(next) => top += next,
				None => break band,
			}
		};
		// 左から書く向きの左と、右から書く向きの右が、読み始める側になる。
		let at = match is_left != pen.frame.rtl {
			true => band.start,
			false => band.end - width,
		};
		let [before, above] =
			[float.child.cross_margin, float.child.main_margin].map(|side| side[0].unwrap_or(0.0));
		let rect = Rect::new(
			pen.frame.start + at + before,
			top + above,
			float.width,
			float.height,
		);
		let left = pen.frame.visual(at, width);
		let place = (rect, float.child.height);
		let reach = self.finish_item(id, float.item, style, place, pen.flow.inner);

		pen.extent = pen.extent.union(reach);
		pen.floats.last_top = pen.frame.top + top;
		pen.floats.areas.push(Area {
			is_left,
			left,
			right: left + width,
			top: pen.frame.top + top,
			bottom: pen.frame.top + top + height,
		});
	}

	/// 1行を使うブロックの子を置く。
	fn float_child(&mut self, id: NodeId, item: Item, node: NodeId, pen: &mut Pen<'_>) {
		let flow = pen.flow;
		let child = self.float_item(id, item, &flow);
		let style = &child.style.layout;
		let [above, below] = child.main_margin.map(|margin| margin.unwrap_or(0.0));
		let mut top = (pen.y + above).max(pen.cleared(style.clear));
		let is_beside = pen.floats.reaches(pen.frame.top + top);
		let is_root = self.is_flow_root(node);
		let line = Line {
			children: 0..0,
			cross: flow.width(),
			baseline: 0.0,
		};
		let (mut at, mut width) = self.align_child(&child, &line);

		if is_root && is_beside {
			(at, width, top) = self.beside_floats(id, node, &child, top, pen);
		}

		let mut rect = Rect::new(pen.frame.start + at, top, width, 0.0);
		let (output, reach) = if !is_root && (is_beside || self.holds_float(node)) {
			let constraint = self.constraint(style, width, child.height, flow.inner);
			let edges = Edges::new(style, constraint.basis);
			let frame = Frame::new(
				pen.frame.visual(at, width),
				pen.frame.top + top,
				width,
				&edges,
				child.style.text.rtl,
			);
			let output = self.place_beside(node, constraint, &edges, (&mut *pen.floats, frame));

			rect.height = output.height;

			(output, self.settle_item(id, item, style, rect, flow.inner))
		} else {
			let output = self.child_height(id, &child, width, child.height, &flow, Pass::Measure);

			rect.height = output.height;

			let place = (rect, child.height);

			(output, self.finish_item(id, item, style, place, flow.inner))
		};

		pen.extent = pen.extent.union(reach);
		pen.baseline.get_or_insert(top + output.baseline);
		pen.y = top + output.height + below;
	}

	/// 回り込みを共有しないブロックを、浮動要素に重ならない所に置く。始まりからの位置、幅、上端を返す。
	fn beside_floats(
		&mut self,
		id: NodeId,
		node: NodeId,
		child: &Child,
		mut top: f32,
		pen: &Pen<'_>,
	) -> (f32, f32, f32) {
		let inner = pen.flow.width();
		let [before, after] = child.cross_margin;
		let fills = child.fixed_cross.is_none()
			&& (child.stretches() || (child.ratio_width.is_none() && !self.has_own_width(node)));
		// これまでに試した高さ。高い箱ほど、多くの浮動要素に触れる。
		let mut tall = 0.0;

		loop {
			let (band, exclusions) = pen.band(top, tall);
			let start = band.start.max(before.unwrap_or(0.0));
			let room = band.end.min(inner - after.unwrap_or(0.0)) - start;
			let width = match fills {
				true => limit(room.max(0.0), child.cross_limits),
				false => child.cross,
			};
			let is_limited = band.is_limited(inner);

			if is_limited
				&& (width > room + TOLERANCE || room <= 0.0)
				&& let Some(next) = next_opening(&exclusions, 0.0)
			{
				top += next;
				tall = 0.0;
				continue;
			}

			let output =
				self.child_height(id, child, width, child.height, &pen.flow, Pass::Measure);

			if LineBand::new(&exclusions, inner, 0.0, output.height).is_narrower(band) {
				tall = output.height;
				continue;
			}

			let free = (room - width).max(0.0);
			let at = match (before, after) {
				(None, None) => start + free / 2.0,
				(None, Some(_)) => start + free,
				_ => start,
			};

			return (at, width, top);
		}
	}

	/// 外側と回り込みを共有するブロックの中身を置く。結果は外側の浮動要素にもよるので、覚えない。
	fn place_beside(
		&mut self,
		id: NodeId,
		constraint: Constraint,
		edges: &Edges,
		(floats, frame): (&mut Floats, Frame),
	) -> Output {
		let style = self.style(id);

		self.node(id).layout.padding = edges.padding;
		let mut output = self.float_block(id, &style, constraint, edges, (floats, frame, false));

		if let (None, Some(ratio)) = (constraint.height, style.layout.aspect_ratio) {
			let sides = [edges.x(), edges.y()];
			let border_box = style.layout.border_box;
			let height = ratio_size(constraint.width, ratio, false, border_box, sides);
			// 最小の指定がなければ、縦横比を守るより中身が収まることを優先する。
			let least = match style.layout.min_height {
				Some(_) => constraint.min_height,
				None => output.height,
			};

			output.height = height.min(constraint.max_height).max(least);
		}

		if style.text.rtl {
			self.mirror(id, edges, constraint.width);
		}

		if let Some((key, previous)) = self.sizes(id).current.take() {
			self.remember(id, key, previous);
		}
		output
	}

	/// 続いた段落と箱を、浮動要素を避けながら行に並べる。間にある浮動要素も置く。
	fn float_lines(&mut self, id: NodeId, items: &[Item], lines: &Flow, pen: &mut Pen<'_>) {
		let mut children = Vec::new();
		// 前にある箱の数と、浮動要素。
		let mut waiting: Vec<(usize, Item)> = Vec::new();
		let anchored = self.anchored_floats(id, items);
		let is_waiting = |item: &Item| anchored.iter().any(|(_, node)| Item::Node(*node) == *item);
		let boxes = (items.iter())
			.filter(|item| !self.is_floating_item(**item))
			.count();

		for item in items {
			if self.is_floating_item(*item) {
				// 文章の途中の浮動要素は、その段落の後で加える。
				if !is_waiting(item) {
					waiting.push((children.len(), *item));
				}

				continue;
			}

			let mut child = self.float_item(id, *item, lines);

			// 1つだけの段落は、置くときに行ごとの幅で並べる。
			if boxes > 1 || matches!(item, Item::Node(_)) {
				self.measure_cross(id, std::slice::from_mut(&mut child), lines);
			}

			children.push(child);

			if let Item::Run(run) = item {
				let own = anchored.iter().filter(|(owner, _)| owner == run);
				let count = children.len();

				waiting.extend(own.map(|(_, node)| (count, Item::Node(*node))));
			}
		}

		let mut start = 0;

		while start < children.len() {
			start = self.float_line(id, (&children[..], start), &mut waiting, lines, pen);
		}

		for (_, item) in waiting {
			let float = self.size_float(id, item, &pen.flow);

			self.settle_float(id, &float, pen.y, pen);
		}
	}

	/// 段落の途中にある浮動要素を、段落の番号と合わせて返す。
	fn anchored_floats(&self, id: NodeId, items: &[Item]) -> Vec<(usize, NodeId)> {
		let runs = &self.tree.nodes[&id].layout.runs;
		let mut found = Vec::new();

		for item in items {
			if let Item::Run(index) = item {
				let floats = runs[*index].floats.iter();

				found.extend(floats.map(|(node, _)| (*index, *node)));
			}
		}

		found
	}

	/// 浮動要素かを返す。
	fn is_floating_item(&self, item: Item) -> bool {
		match item {
			Item::Node(node) => self.tree.nodes[&node].style.layout.is_float(),
			Item::Run(_) => false,
		}
	}

	/// `start` 番目の箱から始まる1行を置き、次の行の始まりを返す。
	fn float_line(
		&mut self,
		id: NodeId,
		(children, start): (&[Child], usize),
		waiting: &mut Vec<(usize, Item)>,
		lines: &Flow,
		pen: &mut Pen<'_>,
	) -> usize {
		let inner = lines.width();
		let mut top = pen.y;
		// これまでに試した行の高さ。高い行ほど、多くの浮動要素に触れる。
		let mut tall = 0.0;

		loop {
			let (band, exclusions) = pen.band(top, tall);
			let (mut end, mut used) = (start, 0.0);

			// 行に入る箱を集める。浮動要素があれば置き、狭くなった範囲で集め直す。
			let float = loop {
				if waiting.first().is_some_and(|(before, _)| *before <= end) {
					break Some(waiting.remove(0).1);
				}

				let Some(child) = children.get(end) else {
					break None;
				};
				let next = child.outer_main();

				if end > start && !band.fits(used + next) {
					break None;
				}

				if end == start
					&& let Item::Run(index) = child.item
					&& (children.len() == 1 || !band.fits(next))
				{
					// 途中の浮動要素は、段落と一緒に置く。
					let own = self.node(id).layout.runs[index].floats.clone();

					waiting.retain(|(_, item)| {
						!own.iter().any(|(node, _)| Item::Node(*node) == *item)
					});
					pen.y = top;
					self.float_run(id, index, &own, pen);
					return start + 1;
				}

				used += next;
				end += 1;
			};

			if let Some(item) = float {
				let float = self.size_float(id, item, &pen.flow);
				let below = match end == start || band.fits(used + float.outer_width()) {
					true => 0.0,
					false => line_box(&children[start..end], lines).cross,
				};

				self.settle_float(id, &float, top + below, pen);
				continue;
			}

			if band.is_limited(inner)
				&& !band.fits(used)
				&& let Some(next) = next_opening(&exclusions, 0.0)
			{
				top += next;
				tall = 0.0;
				continue;
			}

			let members = &children[start..end];
			let line = line_box(members, lines);

			if LineBand::new(&exclusions, inner, 0.0, line.cross).is_narrower(band) {
				tall = line.cross;
				continue;
			}

			let free = (band.end - band.start - used).max(0.0);
			let mut at = band.start + distribute(lines.justify, free, members.len()).0;

			for child in members {
				let [before, after] = child.main_margin.map(|margin| margin.unwrap_or(0.0));
				let (offset, height) = self.align_child(child, &line);
				let rect = Rect::new(
					pen.frame.start + at + before,
					top + offset,
					child.main,
					height,
				);
				let reach = self.finish_child(id, child, rect, lines);

				pen.extent = pen.extent.union(reach);
				at += before + child.main + after;
			}

			pen.baseline.get_or_insert(top + line.baseline);
			pen.y = top + line.cross;
			return end;
		}
	}

	/// 段落を、行ごとに浮動要素を避けて置く。`floats` は、段落の途中の浮動要素と文字の位置。
	fn float_run(
		&mut self,
		id: NodeId,
		index: usize,
		floats: &[(NodeId, usize)],
		pen: &mut Pen<'_>,
	) {
		let width = pen.flow.width();
		let top = pen.y;
		let mut layout = self.wrap_run(id, index, pen);

		for (node, offset) in floats {
			let float = self.size_float(id, Item::Node(*node), &pen.flow);
			let caret = layout.caret_at(TextPosition {
				offset: *offset,
				line_end: true,
			});
			let middle = caret.y + caret.height / 2.0;
			let before = layout.selection(0..*offset);
			// 同じ行の、浮動要素より前にある文字の幅。
			let used: f32 = (before.iter())
				.filter(|part| part.y <= middle && middle < part.bottom())
				.map(|part| part.width)
				.sum();
			let (band, _) = pen.band(top + caret.y, 0.0);
			let at = match band.fits(used + float.outer_width()) {
				true => caret.y,
				false => caret.bottom(),
			};

			self.settle_float(id, &float, top + at, pen);
			layout = self.wrap_run(id, index, pen);
		}

		let height = layout.size().height;
		let rect = Rect::new(pen.frame.start, top, width, height);
		let baseline = top + layout.baseline();
		let run = &mut self.node(id).layout.runs[index];

		run.shown = Some(layout);
		run.rect = rect;
		pen.extent = pen.extent.union(Bounds::new(rect));
		pen.baseline.get_or_insert(baseline);
		pen.y = top + height;
	}

	/// 段落を、いまの位置にある浮動要素を避けて行に分ける。
	fn wrap_run(&mut self, id: NodeId, index: usize, pen: &Pen<'_>) -> Rc<dyn TextLayout> {
		let width = pen.flow.width();
		// 文字の左右は、書く向きに関係なく見た目の向きで決まる。
		let exclusions = pen.floats.exclusions(&pen.frame, pen.y, true);
		let node = self.tree.nodes.get_mut(&id).expect("配置中の要素は残る");
		let run = &mut node.layout.runs[index];

		match exclusions.is_empty() {
			true => run.layout(self.text, Some(width)),
			false => run.layout_around(self.text, width, &exclusions),
		}
	}
}

/// 1行の高さと基線を求める。
fn line_box(members: &[Child], lines: &Flow) -> Line {
	let mut line = [Line {
		children: 0..members.len(),
		cross: 0.0,
		baseline: 0.0,
	}];

	size_lines(members, &mut line, &mut { *lines });
	let [line] = line;

	line
}
