//! 奥行きのある変形を、画面へ投影する平面の並びにする。
//!
//! `transform-style: preserve-3d` の要素は、子を同じ空間に置く。その中の要素を1枚ずつの平面に
//! 分け、奥から手前の順に描く。交差する平面は切り分けず、全体の前後で順番を決める。
//! 描画と当たり判定は同じ平面を使う。

use ruvo_platform::{NodeId, Point, Projection, Rect};

use crate::containing::ancestors;
use crate::css::style::{Display, Overflow, PaintStyle, Style};
use crate::space::Space;
use crate::tree::{Node, Tree};

/// 奥行きの違いとみなす、最も小さい長さ。
const CLOSE: f32 = 0.01;
/// 前後を1組ずつ比べる平面の数の上限。これより多ければ、中央の奥行きだけで並べる。
const MAX_PAIRS: usize = 100;

/// 空間の中の1枚の平面。1つの要素の中身を描く。
pub struct Plane {
	pub id: NodeId,
	/// 変形する前の、枠の左上の位置。
	pub at: Point,
	/// 変形する前の座標から、まとまりの外側の座標への変形。
	pub space: Space,
}

/// 前後を比べるための、平面の形。
struct Face {
	plane: Plane,
	/// 投影した4つの角。視点より手前にかかる平面では `None`。
	corners: Option<[[f32; 3]; 4]>,
	/// 中央の奥行き。大きいほど手前になる。
	depth: f32,
}

/// 子を同じ空間に置く要素かを返す。中身を1枚にまとめる指定があれば、奥行きは残らない。
fn is_deep(style: &Style) -> bool {
	let (layout, paint) = (&style.layout, &style.paint);

	paint.keeps_depth
		&& paint.opacity >= 1.0
		&& paint.filter.is_empty()
		&& paint.backdrop_filter.is_empty()
		&& [layout.overflow_x, layout.overflow_y] == [Overflow::Visible; 2]
}

/// 子を同じ空間に置く要素かを返す。
pub fn keeps_depth(tree: &Tree, id: NodeId) -> bool {
	tree.get(id).is_some_and(|node| is_deep(&node.style))
}

/// 親と同じ空間の、別の平面になる要素かを返す。
pub fn is_plane(tree: &Tree, id: NodeId) -> bool {
	joins_space(tree, &tree.nodes[&id])
}

/// [`is_plane`] を、要素の中身から調べる。
pub fn joins_space(tree: &Tree, node: &Node) -> bool {
	let paint = &node.style.paint;

	if !paint.has_transform() && !paint.hides_back && !is_deep(&node.style) {
		return false;
	}

	let mut parent = node.parent.and_then(|id| tree.get(id));

	while let Some(outer) = parent
		&& outer.style.layout.display == Display::Contents
	{
		parent = outer.parent.and_then(|id| tree.get(id));
	}

	parent.is_some_and(|parent| is_deep(&parent.style))
}

/// 平面の中だけの変形では表せない要素かを返す。
pub fn has_depth(tree: &Tree, id: NodeId) -> bool {
	let node = &tree.nodes[&id];
	let (paint, rect) = (&node.style.paint, node.layout.rect);

	is_deep(&node.style)
		|| paint.has_transform()
			&& (paint.flat_matrix(rect.width, rect.height).is_none()
				|| outer_lens(tree, id, Point::default()).is_some())
}

/// 要素の変形を、枠の左上を `at` に置いた座標で返す。
fn own_space(paint: &PaintStyle, at: Point, rect: Rect) -> Space {
	paint.space(rect.width, rect.height).around(at.x, at.y, 0.0)
}

/// 子を見る視点の変形を、枠の左上を `at` に置いた座標で返す。指定がなければ `None`。
fn lens(paint: &PaintStyle, at: Point, rect: Rect) -> Option<Space> {
	let [x, y] = paint.perspective_origin;

	Some(Space::perspective(1.0 / paint.perspective?).around(
		at.x + x.resolve(rect.width),
		at.y + y.resolve(rect.height),
		0.0,
	))
}

/// 親の `perspective` による変形を返す。`at` は要素の枠の左上の位置。
fn outer_lens(tree: &Tree, id: NodeId, at: Point) -> Option<Space> {
	let mut inner = tree.nodes[&id].layout.rect;
	let mut at = at;

	for (ancestor, holds) in ancestors(tree, id) {
		let node = &tree.nodes[&ancestor];
		let offset = match holds {
			true => node.layout.offset(),
			false => Point::default(),
		};

		at.x += offset.x - inner.x;
		at.y += offset.y - inner.y;

		if node.style.layout.display != Display::Contents {
			return lens(&node.style.paint, at, node.layout.rect);
		}

		inner = node.layout.rect;
	}

	None
}

/// 要素の変形を、親の `perspective` も含めて返す。`at` は変形する前の枠の左上の位置。
pub fn space_at(tree: &Tree, id: NodeId, at: Point) -> Space {
	let node = &tree.nodes[&id];
	let own = own_space(&node.style.paint, at, node.layout.rect);

	match outer_lens(tree, id, at) {
		Some(lens) => lens.then_inner(&own),
		None => own,
	}
}

/// [`space_at`] の変形を、枠の左上を原点とする平面の座標で返す。
pub fn projection(tree: &Tree, id: NodeId) -> Projection {
	let node = &tree.nodes[&id];
	let Rect { width, height, .. } = node.layout.rect;
	let lens = outer_lens(tree, id, Point::default());

	// 平面の中だけの変形では、奥行きの計算を通さず、丸めの誤差を増やさない。
	match (lens, node.style.paint.flat_matrix(width, height)) {
		(None, Some(flat)) => flat.into(),
		_ => space_at(tree, id, Point::default()).flatten(),
	}
}

/// 裏返っていて見えない平面かを返す。
pub fn is_hidden(tree: &Tree, plane: &Plane) -> bool {
	tree.nodes[&plane.id].style.paint.hides_back && plane.space.shows_back()
}

/// 要素と、同じ空間にある子孫を、奥から順に並べた平面にする。`at` は変形する前の枠の左上の位置。
///
/// 空間を作らない要素では、自分だけの1枚になる。
pub fn planes(tree: &Tree, id: NodeId, at: Point) -> Vec<Plane> {
	let mut planes = Vec::new();

	gather(tree, id, at, space_at(tree, id, at), &mut planes);
	sorted(tree, planes)
}

/// 平面と、その中の平面を、書かれた順に集める。
fn gather(tree: &Tree, id: NodeId, at: Point, space: Space, planes: &mut Vec<Plane>) {
	let node = &tree.nodes[&id];

	planes.push(Plane { id, at, space });

	if !is_deep(&node.style) {
		return;
	}

	let inner = match lens(&node.style.paint, at, node.layout.rect) {
		Some(lens) => space.then_inner(&lens),
		None => space,
	};

	gather_children(tree, id, at, &inner, planes);
}

/// 子のうち、別の平面になるものを集める。枠を持たない要素の中も調べる。
fn gather_children(tree: &Tree, id: NodeId, at: Point, space: &Space, planes: &mut Vec<Plane>) {
	for child in &tree.nodes[&id].children {
		let node = &tree.nodes[child];
		let rect = node.layout.rect;
		let at = Point {
			x: at.x + rect.x,
			y: at.y + rect.y,
		};

		if node.element().is_none() {
			continue;
		}

		match node.style.layout.display {
			Display::None => {}
			Display::Contents => gather_children(tree, *child, at, space, planes),
			_ if is_plane(tree, *child) => {
				let own = space.then_inner(&own_space(&node.style.paint, at, rect));

				gather(tree, *child, at, own, planes);
			}
			_ => {}
		}
	}
}

/// 平面を奥から順に並べる。同じ奥行きでは、書かれた順を保つ。
fn sorted(tree: &Tree, planes: Vec<Plane>) -> Vec<Plane> {
	if planes.len() < 2 {
		return planes;
	}

	let mut faces: Vec<Face> = (planes.into_iter())
		.map(|plane| Face::new(tree, plane))
		.collect();

	if faces.len() > MAX_PAIRS {
		crate::sort::by(&mut faces, |a, b| a.depth.total_cmp(&b.depth));
		return faces.into_iter().map(|face| face.plane).collect();
	}

	let mut result = Vec::with_capacity(faces.len());

	while !faces.is_empty() {
		// ほかのどれにも隠されうる、最も奥の平面を選ぶ。輪になっていれば、中央の奥行きで選ぶ。
		let last = (0..faces.len()).find(|&index| {
			let mut others = faces.iter().enumerate();

			others.all(|(other, face)| other == index || !face.is_behind(&faces[index]))
		});
		let farthest =
			|| (0..faces.len()).min_by(|&a, &b| faces[a].depth.total_cmp(&faces[b].depth));
		let next = last.or_else(farthest).unwrap_or(0);

		result.push(faces.remove(next).plane);
	}

	result
}

impl Face {
	/// 平面の角を投影する。
	fn new(tree: &Tree, plane: Plane) -> Self {
		let Rect { width, height, .. } = tree.nodes[&plane.id].layout.rect;
		let place = |x: f32, y: f32| {
			plane.space.place(Point {
				x: plane.at.x + width * x,
				y: plane.at.y + height * y,
			})
		};
		let corners = [
			place(0.0, 0.0),
			place(1.0, 0.0),
			place(1.0, 1.0),
			place(0.0, 1.0),
		];
		let depth = place(0.5, 0.5).map_or(f32::INFINITY, |center| center[2]);
		let corners = match corners {
			[Some(a), Some(b), Some(c), Some(d)] => Some([a, b, c, d]),
			_ => None,
		};

		Self {
			plane,
			corners,
			depth,
		}
	}

	/// 画面の上で重なりうる平面のうち、もう片方より奥にあるかを返す。
	fn is_behind(&self, other: &Self) -> bool {
		let (Some(own), Some(others)) = (&self.corners, &other.corners) else {
			return self.depth < other.depth;
		};
		let is_apart = [0, 1].into_iter().any(|axis| {
			let range = |corners: &[[f32; 3]; 4]| {
				let values = corners.map(|corner| corner[axis]);

				(
					values.into_iter().fold(f32::INFINITY, f32::min),
					values.into_iter().fold(f32::NEG_INFINITY, f32::max),
				)
			};
			let ((low, high), (other_low, other_high)) = (range(own), range(others));

			high <= other_low + CLOSE || other_high <= low + CLOSE
		});

		if is_apart {
			return false;
		}

		// 片方の平面を境に、もう片方がすべて同じ側にあれば、前後が決まる。
		if let Some(side) = side_of(own, others) {
			return side < 0.0;
		}

		match side_of(others, own) {
			Some(side) => side > 0.0,
			None => self.depth < other.depth - CLOSE,
		}
	}
}

/// 平面 `base` から見て `shape` がどちら側にあるかを返す。正なら奥、負なら手前、同じ平面なら0。
/// 両側にまたがるか、`base` が真横を向いていれば `None`。
fn side_of(base: &[[f32; 3]; 4], shape: &[[f32; 3]; 4]) -> Option<f32> {
	let along = |to: usize| [0, 1, 2].map(|axis| base[to][axis] - base[0][axis]);
	let (across, down) = (along(1), along(3));
	let normal = [
		across[1] * down[2] - across[2] * down[1],
		across[2] * down[0] - across[0] * down[2],
		across[0] * down[1] - across[1] * down[0],
	];
	let length = normal.iter().map(|value| value * value).sum::<f32>().sqrt();

	if length <= 0.0 || normal[2].abs() < length * 1e-4 {
		return None;
	}

	// 手前を向いた法線で測る。
	let unit = normal.map(|value| value / length * normal[2].signum());
	let (mut low, mut high) = (0.0f32, 0.0f32);

	for corner in shape {
		let distance: f32 = (0..3)
			.map(|axis| (corner[axis] - base[0][axis]) * unit[axis])
			.sum();

		low = low.min(distance);
		high = high.max(distance);
	}

	match (low < -CLOSE, high > CLOSE) {
		(false, false) => Some(0.0),
		(true, false) => Some(1.0),
		(false, true) => Some(-1.0),
		(true, true) => None,
	}
}
