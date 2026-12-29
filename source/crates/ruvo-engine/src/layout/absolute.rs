//! `position: absolute` と `fixed` の要素の配置。

use ruvo_platform::{NodeId, Point, Rect, Viewport};

use super::flex::limit;
use super::{Edges, GridLines, Item, Layouter, outer_size, ratio_width};
use crate::containing::Basis;
use crate::css::style::{Align, Direction, Display, Justify, LayoutStyle, Wrap};
use crate::tree::Node;

impl Layouter<'_> {
	/// 並びから外れた要素を、外側のものから順に置く。
	pub(super) fn place_out_of_flow(&mut self, viewport: &Viewport) {
		let root = self.tree.root;
		let mut list: Vec<(usize, NodeId)> = (self.tree.out_of_flow.iter())
			.filter_map(|id| {
				let mut depth = 0;
				let last = self.tree.path(*id).inspect(|_| depth += 1).last();

				(last == root && Some(*id) != root).then_some((depth, *id))
			})
			.collect();

		list.sort_unstable();

		for (_, id) in list {
			self.place_absolute(id, viewport);
		}
	}

	/// 基準になる四角形を、`parent` の枠の左上を原点として返す。基準の書字方向が右から左かも返す。
	/// Grid が基準の子は、`own` の `grid-column` と `grid-row` で決まる場所を基準にする。
	fn containing_block(
		&self,
		parent: NodeId,
		own: &LayoutStyle,
		basis: Basis,
		viewport: &Viewport,
	) -> (Rect, bool) {
		let mut offset = Point::default();

		for id in self.tree.path(parent) {
			let node = &self.tree.nodes[&id];
			let rect = node.layout.rect;
			let style = &node.style;

			if basis.accepts(node) {
				let whole = Rect::new(offset.x, offset.y, rect.width, rect.height);

				let mut block = whole.inset(style.layout.border_insets());

				if id == parent
					&& let Some(lines) = &node.layout.grid_lines
				{
					block = self.grid_area(node, lines, own, block);
				}

				return (block, style.text.rtl);
			}

			offset.x -= rect.x;
			offset.y -= rect.y;
		}

		let rtl = (self.tree.root).is_some_and(|root| self.tree.nodes[&root].style.text.rtl);

		(
			Rect::new(offset.x, offset.y, viewport.width, viewport.height),
			rtl,
		)
	}

	/// 線で決まる場所を返す。`auto` の側は、余白の外側の端 `block` を使う。
	fn grid_area(&self, node: &Node, lines: &GridLines, own: &LayoutStyle, block: Rect) -> Rect {
		let layout = &node.layout;
		let border = node.style.layout.border;
		let origin = [border[3] + layout.padding[3], border[0] + layout.padding[0]];
		let whole = [
			[block.x, block.x + block.width],
			[block.y, block.y + block.height],
		];
		let side = |axis: usize, lines: [Option<f32>; 2]| {
			// 横は左から右で並べた位置なので、右から左の向きでは裏返す。
			let mirrored = axis == 0 && node.style.text.rtl;
			let edge = block.x + block.width - layout.padding[1];
			let at = |line: f32| match mirrored {
				true => edge - line,
				false => origin[axis] + line,
			};
			let mut found = lines.map(|line| line.map(at));

			if mirrored {
				found.reverse();
			}

			[
				found[0].unwrap_or(whole[axis][0]),
				found[1].unwrap_or(whole[axis][1]),
			]
		};
		let [left, right] = side(0, lines.range(0, &own.grid_column));
		let [top, bottom] = side(1, lines.range(1, &own.grid_row));

		Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
	}

	/// 1つの要素を置く。
	fn place_absolute(&mut self, id: NodeId, viewport: &Viewport) {
		let style = self.style(id);
		let style = &style.layout;
		// 箱のない親は、実際に並べる親と同じ位置にある。
		let Some(parent) = self.tree.box_parent(id) else {
			return;
		};

		if self
			.tree
			.path(id)
			.any(|id| self.tree.nodes[&id].style.layout.display == Display::None)
		{
			return;
		}

		let Some(basis) = Basis::of(self.tree, id) else {
			return;
		};
		let (block, rtl) = self.containing_block(parent, style, basis, viewport);
		let edges = Edges::new(style, block.width);
		let inset = [
			style.inset[0].map(|length| length.resolve(block.height)),
			style.inset[1].map(|length| length.resolve(block.width)),
			style.inset[2].map(|length| length.resolve(block.height)),
			style.inset[3].map(|length| length.resolve(block.width)),
		];
		let margin = |side: usize| style.margin[side].map_or(0.0, |m| m.resolve(block.width));
		let room_x =
			block.width - inset[1].unwrap_or(0.0) - inset[3].unwrap_or(0.0) - margin(1) - margin(3);
		let size_x = |length| outer_size(length, Some(block.width), style.border_box, edges.x());
		let size_y = |length| outer_size(length, Some(block.height), style.border_box, edges.y());
		let ratio = self.aspect_ratio(id, &self.style(id));
		// 比率があるときは、幅が決まらない場合だけ、上下の指定で高さを決める。
		let stretches_x = inset[1].is_some() && inset[3].is_some();
		let follows_height = style.width.is_none() && !stretches_x && !self.is_image(id);
		let height = size_y(style.height).or_else(|| {
			let room = block.height - inset[0]? - inset[2]? - margin(0) - margin(2);

			(ratio.is_none() || follows_height).then_some(room.max(0.0))
		});
		// 中身と幅の基準にもなるので、先に最小と最大に収める。
		let limits = (size_y(style.min_height), size_y(style.max_height));
		let height = height.map(|height| limit(height, limits));
		let width = size_x(style.width)
			.or_else(|| Some(ratio_width(style, ratio?, height?, [edges.x(), edges.y()])))
			.or_else(|| stretches_x.then_some(room_x.max(0.0)))
			.unwrap_or_else(|| self.fit_width(parent, Item::Node(id), room_x.max(0.0), height))
			.min(size_x(style.max_width).unwrap_or(f32::INFINITY))
			.max(size_x(style.min_width).unwrap_or(0.0));
		let constraint = self.constraint(
			style,
			width,
			height,
			[Some(block.width), Some(block.height)],
		);
		let output = self.place(id, constraint);
		let still = self.static_position(
			parent,
			id,
			width + margin(1) + margin(3),
			output.height + margin(0) + margin(2),
		);
		let along = |start: usize, end: usize, base: f32, room: f32, size: f32, still: f32| {
			let autos = [style.margin[start], style.margin[end]].map(|m| m.is_none());

			match (inset[start], inset[end]) {
				(Some(before), Some(after)) => {
					let free = room - before - after - size - margin(start) - margin(end);
					let at = base + before + margin(start);

					match autos {
						// 右から左の向きでは、余るか足りない分を左に回す。
						[false, false] if start == 3 && rtl => at + free,
						[true, true] if start == 3 && rtl && free < 0.0 => at + free,
						[true, true] => at + free.max(0.0) / 2.0,
						[true, false] => at + free,
						_ => at,
					}
				}
				(Some(before), None) => base + before + margin(start),
				(None, Some(after)) => base + room - after - margin(end) - size,
				(None, None) => still + margin(start),
			}
		};
		let rect = Rect::new(
			along(3, 1, block.x, block.width, width, still.x),
			along(0, 2, block.y, block.height, output.height, still.y),
			width,
			output.height,
		);

		self.node(id).layout.rect = rect;
	}

	/// 位置の指定がないときの、外側の余白も含めた箱の左上を、親の中身に1つだけあるものとして返す。
	fn static_position(&self, parent: NodeId, id: NodeId, width: f32, height: f32) -> Point {
		let node = &self.tree.nodes[&parent];
		let child = &self.tree.nodes[&id].style;
		let style = &child.layout;
		let own = &node.style.layout;
		let rtl = node.style.text.rtl;
		let (rect, padding) = (node.layout.rect, node.layout.padding);
		let start = [padding[3] + own.border[3], padding[0] + own.border[0]];
		let end = [
			rect.width - padding[1] - own.border[1] - width,
			rect.height - padding[2] - own.border[2] - height,
		];
		let turned = child.text.rtl != rtl;
		let part = |align: Align| match align {
			Align::End => 1.0,
			Align::Center => 0.5,
			_ => 0.0,
		};
		let align = style.align_self.unwrap_or(own.align_items);
		let [x, y] = match own.display {
			Display::Flex => {
				let row = own.is_row();
				let reverse = matches!(
					own.direction,
					Direction::RowReverse | Direction::ColumnReverse
				);
				let wraps_back = own.wrap == Wrap::WrapReverse;
				let main = match own.justify_content.along(row, reverse, rtl) {
					Justify::End => 1.0,
					Justify::Center | Justify::Around | Justify::Evenly => 0.5,
					_ => 0.0,
				};
				let cross = part(align.along(wraps_back, !row && turned));
				let main = if reverse { 1.0 - main } else { main };
				let cross = if wraps_back { 1.0 - cross } else { cross };

				match row {
					true => [main, cross],
					false => [cross, main],
				}
			}
			Display::Grid => {
				let across = style.justify_self.unwrap_or(own.justify_items);

				[
					part(across.across(rtl).along(false, turned)),
					part(align.along(false, false)),
				]
			}
			_ => [0.0, 0.0],
		};
		// ここまでの横の値は、読み始める側からの割合。
		let x = if rtl { 1.0 - x } else { x };

		Point {
			x: start[0] + (end[0] - start[0]) * x,
			y: start[1] + (end[1] - start[1]) * y,
		}
	}
}
