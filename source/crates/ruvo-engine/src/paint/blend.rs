//! `GlassContainer` の中の近いガラスを、1つの形につないで描く。OS のガラスを使えないときの描き方。
//!
//! 主な機能
//! - 中のガラスは、影、背景、枠線を後回しにして、まとまりを描き終えてから近さを調べる
//! - `spacing` より近いガラスは、角丸の四角形の距離をなめらかにつないだ輪郭にする
//! - 離れているガラスは、これまでどおり1つずつ描く

use std::collections::HashMap;
use std::sync::Arc;

use ruvo_platform::{
	Brush, Color, Command, FillRule, LineCap, LineJoin, NodeId, PathSegment, Point, Rect,
	RoundedRect, Stroke, VectorPath,
};

use super::Painter;
use super::boxes::outer_shape;
use super::geometry::Geometry;
use super::overlay::bounds;
use crate::css::style::Style;

/// 輪郭を調べる升目の大きさ(px)。
const STEP: f32 = 2.0;
/// 升目の数の上限。超える大きさでは升目を粗くする。
const CELLS: f32 = 120_000.0;

/// 描いている途中のまとまり。
pub struct Group {
	id: NodeId,
	/// この距離(px)より近いガラスをつなげる。
	spacing: f32,
	/// まとまりの中身の命令が始まる位置。
	start: usize,
	/// 今描いている、まとまりの直接の子の命令が始まる位置。
	child: usize,
	members: Vec<Member>,
}

impl Group {
	/// `start` から中身を描くまとまりを作る。
	pub fn new(id: NodeId, spacing: f32, start: usize) -> Self {
		Self {
			id,
			spacing,
			start,
			child: start,
			members: Vec::new(),
		}
	}
}

/// まとまりの中のガラス1つ。
struct Member {
	node: NodeId,
	/// 影、背景、枠線を入れる位置。
	slot: usize,
	/// まとまりの直接の子の命令が始まる位置。
	anchor: usize,
	/// 要素の中の座標での枠。
	rect: Rect,
}

/// まとまりの座標に直したガラス。
struct Placed {
	index: usize,
	shape: RoundedRect,
	transformed: bool,
}

impl<'a> Painter<'a> {
	/// まとまりの直接の子を描き始める位置を覚える。
	pub(super) fn blend_child(&mut self, parent: Option<NodeId>) {
		let at = self.commands.len();

		if let Some(group) = &mut self.blend
			&& parent == Some(group.id)
		{
			group.child = at;
		}
	}

	/// まとまりの中のガラスなら、影、背景、枠線を後回しにする。後回しにしたら真。
	pub(super) fn blend_defer(&mut self, id: NodeId, rect: Rect) -> bool {
		let tree = self.tree;
		let glass =
			(tree.nodes[&id].element()).is_some_and(|element| element.text("data-glass").is_some());
		let slot = self.commands.len();
		let Some(group) = &mut self.blend else {
			return false;
		};

		// ガラスの中のガラスは、外側とつなげると消えるので、そのまま描く。
		let nested = tree
			.path(id)
			.any(|above| group.members.iter().any(|member| member.node == above));

		if !glass || nested {
			return false;
		}

		group.members.push(Member {
			node: id,
			slot,
			anchor: group.child,
			rect,
		});
		true
	}

	/// まとまりを描き終えたら、つながるガラスは1つの形に、ほかは1つずつ描く。
	pub(super) fn blend_finish(&mut self, group: Group) {
		let placed = self.place(&group);
		let clusters = cluster(&placed, group.spacing);
		let mut inserts: Vec<(usize, Vec<Command>)> = Vec::new();

		for cluster in clusters {
			let parts: Vec<&Placed> = cluster.iter().map(|&at| &placed[at]).collect();

			if let [only] = parts[..] {
				let member = &group.members[only.index];

				inserts.push((member.slot, self.alone(member)));
				continue;
			}

			let first = &group.members[parts[0].index];
			// 変形の中の位置には、まとまりの座標で描けないので、直接の子の手前に入れる。
			let at = match parts[0].transformed {
				true => first.anchor,
				false => first.slot,
			};

			inserts.push((at, self.merged(&group, &parts)));
		}

		// 後ろから入れると、前の位置がずれない。
		crate::sort::by_key(&mut inserts, |(at, _)| *at);

		for (at, commands) in inserts.into_iter().rev() {
			let added = commands.len();

			if added == 0 {
				continue;
			}

			self.commands.splice(at..at, commands);
			self.controls.shift(at, added);

			if let Some(moving) = &mut self.moving {
				moving.shift(at, added);
			}
		}
	}

	/// 各ガラスの形を、まとまりの座標に直す。
	fn place(&self, group: &Group) -> Vec<Placed> {
		let mut geometry = Geometry::default();
		let mut at = group.start;
		let mut placed = Vec::with_capacity(group.members.len());

		for (index, member) in group.members.iter().enumerate() {
			for command in &self.commands[at..member.slot] {
				geometry.update(command);
			}

			at = member.slot;

			let style = &self.tree.nodes[&member.node].style;

			if style.text.hidden {
				continue;
			}

			// 切り抜きの内側だけではなく、変形したガラス全体の輪郭をつなぐ。
			let rect = bounds(&geometry.transform(), member.rect);

			if rect.width <= 0.0 || rect.height <= 0.0 {
				continue;
			}

			// 拡大と縮小に合わせて、角の丸みも変える。
			let scale = (rect.width / member.rect.width).min(rect.height / member.rect.height);
			let mut shape = outer_shape(style, member.rect);

			for radius in &mut shape.radii {
				radius.width *= scale;
				radius.height *= scale;
			}

			shape.rect = rect;
			placed.push(Placed {
				index,
				shape,
				transformed: geometry.transformed(),
			});
		}

		placed
	}

	/// つながらないガラスの影、背景、枠線を描く。
	fn alone(&mut self, member: &Member) -> Vec<Command> {
		let tree = self.tree;
		let node = &tree.nodes[&member.node];

		if node.style.text.hidden {
			return Vec::new();
		}

		let held = std::mem::take(&mut self.commands);

		self.decorations(node, &node.style, member.rect);
		std::mem::replace(&mut self.commands, held)
	}

	/// つながるガラスを、1つの形として描く命令を返す。
	fn merged(&self, group: &Group, parts: &[&Placed]) -> Vec<Command> {
		let tree = self.tree;
		let style_of =
			|part: &Placed| -> &'a Style { &tree.nodes[&group.members[part.index].node].style };
		let first = style_of(parts[0]);
		let shapes: Vec<RoundedRect> = parts.iter().map(|part| part.shape).collect();
		let path = Arc::new(outline(&shapes, group.spacing));
		let area = shapes
			.iter()
			.skip(1)
			.fold(shapes[0].rect, |all, shape| union(all, shape.rect));
		let mut commands = Vec::new();

		for part in parts {
			for shadow in style_of(part).paint.shadows.iter().rev() {
				commands.push(Command::Shadow {
					shape: RoundedRect {
						rect: part.shape.rect.offset(shadow.x, shadow.y),
						..part.shape
					},
					blur: shadow.blur,
					color: shadow.color,
					cutout: Some(part.shape),
				});
			}
		}

		if !first.paint.backdrop_filter.is_empty() {
			// つないだ部分は四角形からはみ出すので、調べる範囲を広げる。
			let reach = group.spacing;

			commands.push(Command::Backdrop {
				shape: RoundedRect {
					rect: Rect::new(
						area.x - reach,
						area.y - reach,
						area.width + reach * 2.0,
						area.height + reach * 2.0,
					),
					radii: Default::default(),
				},
				filters: first.paint.backdrop_filter.clone(),
				outline: Some(path.clone()),
			});
		}

		commands.push(Command::Path {
			path: path.clone(),
			rule: FillRule::NonZero,
			brush: tints(parts, area, |part| style_of(part).paint.background),
		});

		let width = first.layout.border_insets().top;
		let color = first.paint.border_color[0].unwrap_or(first.color());

		if width > 0.0 && !color.is_transparent() {
			commands.push(Command::Stroke {
				path,
				stroke: Stroke {
					width,
					cap: LineCap::Butt,
					join: LineJoin::Round,
					miter_limit: 4.0,
					dash: Vec::new(),
					dash_offset: 0.0,
				},
				brush: Brush::Solid(color),
			});
		}

		commands
	}
}

/// 色がそろっていれば1色、違えば各ガラスの中心で色が変わる塗り方を返す。
fn tints(parts: &[&Placed], area: Rect, color: impl Fn(&Placed) -> Color) -> Brush {
	let first = color(parts[0]);

	if parts.iter().all(|part| color(part) == first) {
		return Brush::Solid(first);
	}

	let across = area.width >= area.height;
	let (from, length) = match across {
		true => (area.x, area.width),
		false => (area.y, area.height),
	};
	let mut stops: Vec<(f32, Color)> = parts
		.iter()
		.map(|part| {
			let rect = part.shape.rect;
			let middle = match across {
				true => rect.x + rect.width / 2.0,
				false => rect.y + rect.height / 2.0,
			};

			(((middle - from) / length).clamp(0.0, 1.0), color(part))
		})
		.collect();

	crate::sort::by(&mut stops, |a, b| a.0.total_cmp(&b.0));

	let end = |at: f32| match across {
		true => Point { x: at, y: area.y },
		false => Point { x: area.x, y: at },
	};

	Brush::Linear {
		from: end(from),
		to: end(from + length),
		stops,
	}
}

/// 2つの四角形を囲む四角形を返す。
fn union(a: Rect, b: Rect) -> Rect {
	let (left, top) = (a.x.min(b.x), a.y.min(b.y));
	let right = (a.x + a.width).max(b.x + b.width);
	let bottom = (a.y + a.height).max(b.y + b.height);

	Rect::new(left, top, right - left, bottom - top)
}

/// `spacing` より近いもの同士を1つの組にする。組の中と組の順は、描く順のまま。
fn cluster(placed: &[Placed], spacing: f32) -> Vec<Vec<usize>> {
	let mut group: Vec<usize> = (0..placed.len()).collect();

	for a in 0..placed.len() {
		for b in a + 1..placed.len() {
			let (first, second) = (placed[a].shape.rect, placed[b].shape.rect);
			let across = (second.x - first.x - first.width)
				.max(first.x - second.x - second.width)
				.max(0.0);
			let down = (second.y - first.y - first.height)
				.max(first.y - second.y - second.height)
				.max(0.0);

			if across.hypot(down) < spacing {
				let (keep, drop) = (group[a], group[b]);

				for label in &mut group {
					if *label == drop {
						*label = keep;
					}
				}
			}
		}
	}

	let mut clusters: Vec<Vec<usize>> = Vec::new();
	let mut found: HashMap<usize, usize> = HashMap::new();

	for (index, label) in group.into_iter().enumerate() {
		let at = *found.entry(label).or_insert_with(|| {
			clusters.push(Vec::new());
			clusters.len() - 1
		});

		clusters[at].push(index);
	}

	clusters
}

/// 角丸の四角形の縁からの距離と、遠ざかる向きを返す。内側の距離は負。
fn distance(shape: &RoundedRect, x: f32, y: f32) -> (f32, (f32, f32)) {
	let rect = shape.rect;
	let (dx, dy) = (
		x - rect.x - rect.width / 2.0,
		y - rect.y - rect.height / 2.0,
	);
	// 角は左上から時計回り。
	let corner = match (dx >= 0.0, dy >= 0.0) {
		(false, false) => 0,
		(true, false) => 1,
		(true, true) => 2,
		(false, true) => 3,
	};
	let radius = shape.radii[corner]
		.width
		.min(rect.width / 2.0)
		.min(rect.height / 2.0);
	let qx = dx.abs() - rect.width / 2.0 + radius;
	let qy = dy.abs() - rect.height / 2.0 + radius;
	let outside = qx.max(0.0).hypot(qy.max(0.0));
	let value = outside + qx.max(qy).min(0.0) - radius;
	let (gx, gy) = match outside > 0.0 {
		true => (qx.max(0.0) / outside, qy.max(0.0) / outside),
		false if qx > qy => (1.0, 0.0),
		false => (0.0, 1.0),
	};

	(value, (gx * dx.signum(), gy * dy.signum()))
}

/// つないだ形の縁からの距離を返す。
///
/// 向かい合う面ほど強くつなぐ。同じ向きの面はふくらませないので、重ねても大きくならない。
/// 向かい合う平らな面は、すき間が `spacing` より狭いとつながる。
fn blended(shapes: &[RoundedRect], spacing: f32, x: f32, y: f32) -> f32 {
	let (mut value, mut toward) = distance(&shapes[0], x, y);

	for shape in &shapes[1..] {
		let (other, away) = distance(shape, x, y);
		let facing = (1.0 - (toward.0 * away.0 + toward.1 * away.1)) / 2.0;
		let reach = spacing * 2.0 * facing.clamp(0.0, 1.0);
		let near = match reach > 0.0 {
			true => (reach - (value - other).abs()).max(0.0) / reach,
			false => 0.0,
		};
		let share = near / 2.0;
		let (low, high) = match value <= other {
			true => (toward, away),
			false => (away, toward),
		};
		let mixed = (
			low.0 + (high.0 - low.0) * share,
			low.1 + (high.1 - low.1) * share,
		);
		let length = mixed.0.hypot(mixed.1);

		value = value.min(other) - near * near * reach / 4.0;
		toward = match length > 0.0 {
			true => (mixed.0 / length, mixed.1 / length),
			false => low,
		};
	}

	value
}

/// つないだ形の輪郭を、升目を順に調べて折れ線にする。
fn outline(shapes: &[RoundedRect], spacing: f32) -> VectorPath {
	let area = shapes
		.iter()
		.skip(1)
		.fold(shapes[0].rect, |all, shape| union(all, shape.rect));
	let margin = spacing / 2.0 + STEP * 2.0;
	let (left, top) = (area.x - margin, area.y - margin);
	let (width, height) = (area.width + margin * 2.0, area.height + margin * 2.0);
	let step = STEP.max((width * height / CELLS).sqrt());
	let columns = (width / step).ceil() as usize + 1;
	let rows = (height / step).ceil() as usize + 1;
	let place = |column: usize, row: usize| (left + column as f32 * step, top + row as f32 * step);
	let values: Vec<f32> = (0..rows)
		.flat_map(|row| (0..columns).map(move |column| (column, row)))
		.map(|(column, row)| {
			let (x, y) = place(column, row);

			blended(shapes, spacing, x, y)
		})
		.collect();

	// 升目の辺から次の辺への線分。辺は、始まりの点の番号を2倍し、縦の辺には1を足して表す。
	let mut next: HashMap<usize, usize> = HashMap::new();
	let mut starts = Vec::new();

	for row in 0..rows - 1 {
		for column in 0..columns - 1 {
			let at = row * columns + column;
			let corners = [at, at + 1, at + columns + 1, at + columns];
			let inside = corners.map(|corner| values[corner] < 0.0);
			let edges = [at * 2, (at + 1) * 2 + 1, (at + columns) * 2, at * 2 + 1];

			// 時計回りに、内側から外へ出る辺と、次に内側へ入る辺を結ぶ。
			for side in 0..4 {
				if !inside[side] || inside[(side + 1) % 4] {
					continue;
				}

				let entry = (1..4)
					.map(|turn| (side + turn) % 4)
					.find(|&other| !inside[other] && inside[(other + 1) % 4]);

				if let Some(entry) = entry {
					next.insert(edges[side], edges[entry]);
					starts.push(edges[side]);
				}
			}
		}
	}

	// 辺の上で、値が0になる点。
	let crossing = |edge: usize| {
		let from = edge / 2;
		let to = match edge % 2 {
			0 => from + 1,
			_ => from + columns,
		};
		let ratio = values[from] / (values[from] - values[to]);
		let (ax, ay) = place(from % columns, from / columns);
		let (bx, by) = place(to % columns, to / columns);

		Point {
			x: ax + (bx - ax) * ratio,
			y: ay + (by - ay) * ratio,
		}
	};
	let mut segments = Vec::new();

	for start in starts {
		let Some(mut edge) = next.remove(&start) else {
			continue;
		};

		segments.push(PathSegment::Move(crossing(start)));

		while edge != start {
			segments.push(PathSegment::Line(crossing(edge)));

			match next.remove(&edge) {
				Some(following) => edge = following,
				None => break,
			}
		}

		segments.push(PathSegment::Close);
	}

	VectorPath(segments)
}
