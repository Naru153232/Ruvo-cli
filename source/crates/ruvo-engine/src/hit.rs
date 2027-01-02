//! 点の下にある要素と、スクロールできる範囲を調べる。

use ruvo_platform::{NodeId, Point, Projection, Rect, Transform, Viewport};

use crate::containing::ancestors;
use crate::css::style::{Display, Overflow};
use crate::paint::boxes::{clip_shape, outer_shape};
use crate::paint::clip_path::Outline;
use crate::paint::depth::{self, Plane};
use crate::paint::rows::Window;
use crate::paint::stacking::{Layer, Stacking, is_fixed_to_screen};
use crate::paint::{fixed_origin, stretch};
use crate::pseudo;
use crate::selection::TextPoint;
use crate::space::Space;
use crate::text::Run;
use crate::touch::{PointerEvents, Touch};
use crate::tree::{Node, Tree};

/// 点の下にあるもの。
pub struct Hit {
	pub id: NodeId,
	/// 文字の上なら、最も近い文字の境界。
	pub text: Option<TextPoint>,
}

/// 一番手前にある要素を返す。`point` は画面の左上からの位置。
pub fn hit(tree: &Tree, point: Point) -> Option<NodeId> {
	hit_front(tree, point).map(|hit| hit.id)
}

/// 一番手前にある文字の位置を返す。文字の上でなければ `None`。
pub fn hit_text(tree: &Tree, point: Point) -> Option<TextPoint> {
	hit_front(tree, point)?.text
}

/// 一番手前にある要素と、その文字の位置を返す。
pub fn hit_front(tree: &Tree, point: Point) -> Option<Hit> {
	let search = Search {
		tree,
		stacking: Stacking::new(tree),
		screen: point,
	};

	// 擬似要素の上は、もとの要素を押したことにする。
	search.node(tree.root?, point).map(|hit| Hit {
		id: pseudo::origin(hit.id),
		..hit
	})
}

/// 点の下を、描く順の逆に調べる。
struct Search<'a> {
	tree: &'a Tree,
	stacking: Stacking<'a>,
	/// 画面の左上からの位置。
	screen: Point,
}

/// 切り抜きを確かめ始める要素と、その左上からの位置。描画の [`crate::paint`] と同じ考え方で決める。
#[derive(Clone, Copy)]
struct Frame {
	root: NodeId,
	point: Point,
}

/// 原点をずらす。
fn shift(point: Point, x: f32, y: f32) -> Point {
	Point {
		x: point.x - x,
		y: point.y - y,
	}
}

/// 端より先へ引いて伸ばした中身の上の点を、伸ばす前の位置に戻す。
fn unstretch(node: &Node, point: Point) -> Option<Point> {
	match stretch(node, own_rect(node)) {
		Some(matrix) => Some(matrix.invert()?.apply(point)),
		None => Some(point),
	}
}

impl Search<'_> {
	/// 要素と子孫から探す。`point` は、変形する前の枠の左上からの位置。
	fn node(&self, id: NodeId, point: Point) -> Option<Hit> {
		let node = &self.tree.nodes[&id];
		let style = &node.style;
		let rect = node.layout.rect;

		if style.layout.display == Display::None {
			return None;
		}

		if depth::has_depth(self.tree, id) {
			let planes = depth::planes(self.tree, id, Point::default());

			return planes
				.iter()
				.rev()
				.find_map(|plane| self.plane(plane, point));
		}

		let point = match !style.paint.has_transform() {
			true => point,
			false => {
				let matrix = style.paint.flat_matrix(rect.width, rect.height)?;

				matrix.invert()?.apply(point)
			}
		};

		self.within(id, Frame { root: id, point }, Some(point))
	}

	/// 奥行きのある平面の中から探す。`point` は、空間の外側の座標での位置。
	fn plane(&self, plane: &Plane, point: Point) -> Option<Hit> {
		let outer = self.tree.nodes[&plane.id].parent;

		if depth::is_hidden(self.tree, plane)
			|| outer.is_some_and(|outer| self.tree.blocks_inside(outer))
		{
			return None;
		}

		let point = plane.space.flatten().invert()?.apply(point)?;
		let point = shift(point, plane.at.x, plane.at.y);
		let frame = Frame {
			root: plane.id,
			point,
		};

		self.within(plane.id, frame, Some(point))
	}

	/// 要素と子孫から探す。`point` は枠の左上からの位置で、外側で切り抜かれていれば `None`。
	fn within(&self, id: NodeId, frame: Frame, point: Option<Point>) -> Option<Hit> {
		let node = &self.tree.nodes[&id];
		let style = &node.style;

		if style.layout.display == Display::None {
			return None;
		}

		if style.paint.clip_path.is_some() {
			// 外側で切り抜かれていても、中の一部の要素は見えることがあるので、位置は求め直す。
			let place = point.or_else(|| self.unclipped(frame, id))?;

			if Outline::new(node, style, own_rect(node)).is_some_and(|shape| !shape.contains(place))
			{
				return None;
			}
		}

		let events = node.pointer_events();

		if events == PointerEvents::None {
			return None;
		}

		let inner = events != PointerEvents::BoxOnly;
		let layers = match inner && self.stacking.is_context(id) {
			true => self.stacking.layers(id),
			false => Default::default(),
		};
		let (behind, front) = layers.split_at(layers.partition_point(|layer| layer.z < 0));
		let find =
			|layers: &[Layer]| (layers.iter().rev()).find_map(|layer| self.layer(frame, layer));

		find(front)
			.or_else(|| self.content(id, node, point?).filter(|_| inner))
			.or_else(|| find(behind))
			.or_else(|| {
				let accepts = !style.text.no_pointer
					&& !style.text.hidden
					&& events != PointerEvents::BoxNone;
				let point = point?;
				let touches = || {
					let near = |touch: &Touch| node.is_within(touch.slop, point);

					is_inside(node, point) || node.touch().is_some_and(near)
				};

				(accepts && touches()).then_some(Hit { id, text: None })
			})
	}

	/// 普通の並びの子と、自分の文字から探す。
	fn content(&self, id: NodeId, node: &Node, point: Point) -> Option<Hit> {
		let inner = enter(node, point)?;
		let children = self.stacking.in_flow(id, Window::Hit(inner.y));
		let child = children.iter().rev().find_map(|&child| {
			let at = self.tree.nodes[&child].layout.rect;

			self.node(child, shift(inner, at.x, at.y))
		});

		if child.is_some() {
			return child;
		}

		// 配置し直す前は、消えた要素が段落に残っていることがある。
		let accepts = |id: &NodeId| {
			self.tree.get(*id).is_some_and(|node| {
				let text = &node.style.text;

				!text.no_pointer && !text.hidden && node.pointer_events() != PointerEvents::BoxNone
			})
		};
		let mut runs = node.layout.runs.iter().enumerate();
		let text = runs.find_map(|(index, run)| {
			let (source, offset) = hit_run(run, inner)?;
			let point = TextPoint {
				run: (id, index),
				offset,
			};

			Some(Hit {
				id: source,
				text: Some(point),
			})
		});

		text.filter(|hit| accepts(&hit.id))
	}

	/// 重ね合わせの範囲の段から探す。
	fn layer(&self, frame: Frame, layer: &Layer) -> Option<Hit> {
		// 重ね合わせの段は、外側の `pointerEvents` を通らずに届く。
		let outer = self.tree.nodes[&layer.id].parent;

		if outer.is_some_and(|outer| self.tree.blocks_inside(outer)) {
			return None;
		}

		if layer.fixed {
			let at = fixed_origin(self.tree, layer.id);

			return self.node(layer.id, shift(self.screen, at.x, at.y));
		}

		let point = self.point_in(frame, layer.id);

		match self.stacking.is_leaky(layer.id) {
			true => self.within(layer.id, frame, point),
			false => self.node(layer.id, point?),
		}
	}

	/// 外側の切り抜きを無視して、要素の左上からの位置を返す。変形を逆にたどれなければ `None`。
	fn unclipped(&self, frame: Frame, id: NodeId) -> Option<Point> {
		let mut point = frame.point;

		for (index, (id, holds)) in self.stacking.chain(frame.root, id).iter().enumerate() {
			let node = &self.tree.nodes[id];

			if index > 0 {
				point = shift(point, node.layout.rect.x, node.layout.rect.y);
			}

			if *holds {
				let scroll = node.layout.offset();

				point = shift(unstretch(node, point)?, -scroll.x, -scroll.y);
			}
		}

		let at = self.tree.nodes[&id].layout.rect;

		Some(shift(point, at.x, at.y))
	}

	/// 要素の左上からの位置を返す。外側で切り抜かれていれば `None`。
	fn point_in(&self, frame: Frame, id: NodeId) -> Option<Point> {
		let mut point = frame.point;

		for (index, (id, holds)) in self.stacking.chain(frame.root, id).iter().enumerate() {
			let node = &self.tree.nodes[id];

			if index > 0 {
				point = shift(point, node.layout.rect.x, node.layout.rect.y);
			}

			if *holds {
				point = enter(node, point)?;
			}
		}

		let at = self.tree.nodes[&id].layout.rect;

		Some(shift(point, at.x, at.y))
	}
}

/// 要素の左上からの位置が、枠の中かを返す。丸めた角の外は含まない。
fn is_inside(node: &Node, point: Point) -> bool {
	outer_shape(&node.style, own_rect(node)).contains(point)
}

/// 自分の左上を原点とする枠を返す。
fn own_rect(node: &Node) -> Rect {
	let rect = node.layout.rect;

	Rect::new(0.0, 0.0, rect.width, rect.height)
}

/// 要素の左上からの位置を、中身の座標での位置にする。切り抜きの外なら `None`。
fn enter(node: &Node, point: Point) -> Option<Point> {
	let clip = clip_shape(&node.style, own_rect(node));

	if clip.is_some_and(|shape| !shape.contains(point)) {
		return None;
	}

	let scroll = node.layout.offset();

	Some(shift(unstretch(node, point)?, -scroll.x, -scroll.y))
}

/// 段落の中の、点の下にある文字列の要素と、文字の位置を返す。
fn hit_run(run: &Run, point: Point) -> Option<(NodeId, usize)> {
	if !run.rect.contains(point) {
		return None;
	}

	let layout = run.shown.as_ref()?;
	let offset = layout.offset_at(shift(point, run.rect.x, run.rect.y));

	run.source_at(offset).map(|source| (source, offset))
}

/// 画面上の点を、要素の左上からの位置にする。[`Search::node`] と同じ順に変形とスクロールを戻す。
/// 変形が逆にたどれないときは `None`。
pub fn local_point(tree: &Tree, id: NodeId, point: Point) -> Option<Point> {
	let mut chain = Vec::new();

	for (id, holds) in std::iter::once((id, true)).chain(ancestors(tree, id)) {
		chain.push((id, holds));

		// 固定した要素より上の、位置と変形は影響しない。
		if is_fixed_to_screen(tree, id) {
			break;
		}
	}

	let (top, _) = *chain.last()?;
	let mut point = match is_fixed_to_screen(tree, top) {
		true => {
			let at = fixed_origin(tree, top);

			shift(point, at.x, at.y)
		}
		false => point,
	};
	let mut outer = chain.into_iter().rev().peekable();
	// 同じ空間の平面の並びと、その外側での点の位置。
	let mut shared: Option<(Vec<Plane>, Point)> = None;

	while let Some((id, holds)) = outer.next() {
		let node = &tree.nodes[&id];

		if !depth::is_plane(tree, id) {
			shared = depth::keeps_depth(tree, id)
				.then(|| (depth::planes(tree, id, Point::default()), point));
		}

		let plane = (shared.as_ref()).and_then(|(planes, point)| {
			let plane = planes.iter().find(|plane| plane.id == id)?;

			Some((plane, *point))
		});

		if let Some((plane, outside)) = plane {
			let inside = plane.space.flatten().invert()?.apply(outside)?;

			point = shift(inside, plane.at.x, plane.at.y);
		} else if node.style.paint.has_transform() {
			point = depth::projection(tree, id).invert()?.apply(point)?;
		}

		if let Some((child, _)) = outer.peek() {
			let at = tree.nodes[child].layout.rect;

			if holds {
				let scroll = node.layout.offset();

				point = shift(unstretch(node, point)?, -scroll.x, -scroll.y);
			}

			point = shift(point, at.x, at.y);
		}
	}

	Some(point)
}

/// 画面の左上から見た、枠の左上の位置を返す。変形は考えない。
pub fn screen_rect(tree: &Tree, id: NodeId) -> Rect {
	rect_on_screen(tree, id, false)
}

/// `transform` も含めて、要素が見えている枠を返す。回転したら、それを囲む枠になる。
pub fn shown_rect(tree: &Tree, id: NodeId) -> Rect {
	rect_on_screen(tree, id, true)
}

/// 要素の枠を、祖先のスクロールを含めて画面の座標にする。`moved` なら `transform` も含める。
fn rect_on_screen(tree: &Tree, id: NodeId, moved: bool) -> Rect {
	let size = tree.nodes[&id].layout.rect;
	let mut placed = Placed {
		rect: Rect::new(0.0, 0.0, size.width, size.height),
		matrix: None,
	};

	let mut path = std::iter::once((id, false)).chain(ancestors(tree, id));

	while let Some((mut id, holds)) = path.next() {
		let node = &tree.nodes[&id];
		let mut own = node.layout.rect;

		if holds {
			let scroll = node.layout.offset();

			placed.shift(-scroll.x, -scroll.y);
		}

		if moved && node.style.paint.has_transform() {
			if depth::is_plane(tree, id) {
				let (outer, matrix) = shared_projection(tree, id, &mut path);

				placed.transform(&matrix);
				id = outer;
				own = tree.nodes[&id].layout.rect;
			} else {
				// 描画と当たり判定と同様に、親の遠近と視点も含めて投影する。
				placed.transform(&depth::projection(tree, id));
			}
		}

		if is_fixed_to_screen(tree, id) {
			// 固定した要素は、祖先がスクロールしても動かない。
			let at = fixed_origin(tree, id);

			placed.shift(at.x, at.y);
			break;
		}

		placed.shift(own.x, own.y);
	}

	placed.bounds()
}

/// `preserve-3d` の空間内では奥行きを残し、空間の外に出るところで一度だけ投影する。
/// ほかの平面の重なり順は要らないので、この要素から外側に続く変形だけを合成する。
fn shared_projection(
	tree: &Tree,
	mut id: NodeId,
	path: &mut impl Iterator<Item = (NodeId, bool)>,
) -> (NodeId, Projection) {
	let mut space = depth::space_at(tree, id, Point::default());

	for (parent, holds) in path {
		let rect = tree.nodes[&id].layout.rect;
		let outer = &tree.nodes[&parent];
		let offset = match holds {
			true => outer.layout.offset(),
			false => Point::default(),
		};

		space = Space::translate(rect.x - offset.x, rect.y - offset.y, 0.0).then_inner(&space);
		id = parent;

		if outer.style.layout.display == Display::Contents {
			continue;
		}

		space = depth::space_at(tree, id, Point::default()).then_inner(&space);

		if !depth::is_plane(tree, id) {
			break;
		}
	}

	(id, space.flatten())
}

/// 内側から外側へ動かしている途中の枠。
///
/// 祖先ごとに囲む枠を取ると、回転を打ち消し合うときに広がるので、変形は最後にまとめて当てる。
struct Placed {
	/// 最初の変形より内側での枠。
	rect: Rect,
	/// 最初の変形から外側の動き。変形がなければ `None`。
	matrix: Option<Projection>,
}

impl Placed {
	/// 平行に動かす。
	fn shift(&mut self, x: f32, y: f32) {
		match &mut self.matrix {
			Some(matrix) => {
				*matrix = Projection::from(Transform::translate(x, y)).then_inner(matrix);
			}
			None => self.rect = self.rect.offset(x, y),
		}
	}

	/// 変形を外側に重ねる。
	fn transform(&mut self, outer: &Projection) {
		self.matrix = Some(match &self.matrix {
			Some(matrix) => outer.then_inner(matrix),
			None => *outer,
		});
	}

	/// 動かした後の形を囲む枠を返す。
	fn bounds(&self) -> Rect {
		(self.matrix.as_ref())
			.and_then(|matrix| matrix.bounds(self.rect))
			.unwrap_or(self.rect)
	}
}

/// スクロールできる位置の範囲。逆向きに並べた要素では、始まりの 0 から負の向きに動く。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollRange {
	pub min: Point,
	pub max: Point,
}

impl ScrollRange {
	/// 縦横それぞれの、動ける長さを返す。
	pub fn size(&self) -> Point {
		shift(self.max, self.min.x, self.min.y)
	}

	/// 位置を範囲の中に収める。
	pub fn clamp(&self, at: Point) -> Point {
		Point {
			x: at.x.clamp(self.min.x, self.max.x),
			y: at.y.clamp(self.min.y, self.max.y),
		}
	}
}

/// スクロールできる位置の範囲を返す。
pub fn scroll_range(tree: &Tree, id: NodeId, viewport: &Viewport) -> ScrollRange {
	let node = &tree.nodes[&id];
	let (style, layout) = (&node.style.layout, &node.layout);
	// 根は、キーボードに隠れた部分まで動かせるようにする。
	// 下端の枠(SafeAreaView)がすでに避けた分は、重ねて数えない。
	let hidden = match node.parent {
		None => (viewport.keyboard_height - style.border[2]).max(0.0),
		Some(_) => 0.0,
	};
	let room = |overflow, before: f32, after: f32| match overflow {
		Overflow::Visible | Overflow::Clip => (0.0, 0.0),
		_ => (before.min(0.0), after.max(0.0)),
	};
	let width = layout.rect.width - style.border[1];
	let height = layout.rect.height - style.border[2] - hidden;
	let extent = layout.extent;
	let x = room(
		style.overflow_x,
		extent.left - style.border[3],
		extent.right - width,
	);
	let y = room(
		style.overflow_y,
		extent.top - style.border[0],
		extent.bottom - height,
	);

	ScrollRange {
		min: Point { x: x.0, y: y.0 },
		max: Point { x: x.1, y: y.1 },
	}
}
