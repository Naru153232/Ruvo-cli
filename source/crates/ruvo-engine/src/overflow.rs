//! 中身がどこまではみ出すかを調べ、スクロールできる範囲の元にする。
//!
//! 配置が終わった後に木を一度たどる。変形は配置に影響しないが、はみ出しには影響するので、
//! 配置し直さなかったときも調べ直す。決め方は docs/decisions/scroll-range.md。

use ruvo_platform::{NodeId, Point, Projection, Rect};

use crate::containing::Basis;
use crate::css::style::{Direction, Display, Style, Wrap};
use crate::paint::depth::projection;
use crate::tree::{Node, Tree};

/// 四角形を囲む範囲。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bounds {
	pub left: f32,
	pub top: f32,
	pub right: f32,
	pub bottom: f32,
}

/// 位置の基準になる祖先をまだ見つけていない要素のはみ出し。
struct Escaped {
	basis: Basis,
	bounds: Bounds,
}

/// 調べている途中の結果。
struct Search<'a> {
	tree: &'a Tree,
	escaped: Vec<Escaped>,
	/// スクロールする要素が見せる範囲。
	extents: Vec<(NodeId, Bounds)>,
}

/// 仮想一覧の行を一時的に元の位置へ戻す変形で、スクロール範囲を広げない。
/// 行の中身や、行自体にアプリが指定した変形は従来どおり数える。
fn counts_transform(node: &Node, style: &Style) -> bool {
	style.paint.has_transform() && (!node.is_layout_row() || node.base.paint.has_transform())
}

/// 再配置を伴わなくても、範囲の起点、変形、子の投影や固定の基準が変わりうるかを返す。
pub fn changes(node: &Node, old: &Style, new: &Style) -> bool {
	let (before, after) = (&old.paint, &new.paint);

	old.text.rtl != new.text.rtl
		|| counts_transform(node, old)
		|| counts_transform(node, new)
		|| before.perspective != after.perspective
		|| before.perspective_origin != after.perspective_origin
		|| before.top_layer != after.top_layer
		|| before.holds_fixed() != after.holds_fixed()
}

/// スクロールする要素の `extent` を求め直す。1つでも変わったら `true`。
pub fn update(tree: &mut Tree) -> bool {
	tree.needs_overflow = false;
	let Some(root) = tree.root else {
		return false;
	};
	let mut search = Search {
		tree,
		escaped: Vec::new(),
		extents: Vec::new(),
	};

	search.visit(root);

	let extents = search.extents;
	let mut changed = false;

	for (id, extent) in extents {
		let layout = &mut tree.nodes.get_mut(&id).expect("調べた要素").layout;

		changed |= layout.extent != extent;
		layout.extent = extent;
		tree.index_rows(id);
	}

	changed
}

impl Bounds {
	/// 四角形と同じ範囲を作る。
	pub fn new(rect: Rect) -> Self {
		Self {
			left: rect.x,
			top: rect.y,
			right: rect.right(),
			bottom: rect.bottom(),
		}
	}

	/// 両方を囲む範囲を返す。
	pub fn union(self, other: Self) -> Self {
		Self {
			left: self.left.min(other.left),
			top: self.top.min(other.top),
			right: self.right.max(other.right),
			bottom: self.bottom.max(other.bottom),
		}
	}

	/// `center` の2倍の位置を軸に、左右を裏返す。
	pub fn mirror(self, center: f32) -> Self {
		Self {
			left: center - self.right,
			right: center - self.left,
			..self
		}
	}

	/// 位置をずらす。
	fn offset(self, by: Point) -> Self {
		Self {
			left: self.left + by.x,
			top: self.top + by.y,
			right: self.right + by.x,
			bottom: self.bottom + by.y,
		}
	}

	/// 指定した軸だけを `shape` で切り抜く。何も残らなければ `None`。
	fn clip(mut self, shape: Self, [clips_x, clips_y]: [bool; 2]) -> Option<Self> {
		if clips_x {
			self.left = self.left.max(shape.left);
			self.right = self.right.min(shape.right);
		}

		if clips_y {
			self.top = self.top.max(shape.top);
			self.bottom = self.bottom.min(shape.bottom);
		}

		(self.left <= self.right && self.top <= self.bottom).then_some(self)
	}

	/// 変形した後の形を囲む範囲を返す。
	fn transform(self, matrix: &Projection) -> Self {
		let rect = Rect::new(
			self.left,
			self.top,
			self.right - self.left,
			self.bottom - self.top,
		);

		matrix.bounds(rect).map_or(self, Self::new)
	}
}

/// 横と縦のそれぞれで、右端と下端を始まりとして、左と上へスクロールするかを返す。
pub fn starts_at_end(style: &Style) -> [bool; 2] {
	let (layout, rtl) = (&style.layout, style.text.rtl);

	if layout.display != Display::Flex {
		return [rtl, false];
	}

	let main = matches!(
		layout.direction,
		Direction::RowReverse | Direction::ColumnReverse
	);
	let cross = layout.wrap == Wrap::WrapReverse;

	match layout.is_row() {
		true => [rtl != main, cross],
		false => [rtl != cross, main],
	}
}

impl Search<'_> {
	/// 要素と子孫が占める範囲を、変形した後の、枠の左上を原点とする座標で返す。
	/// 外側の要素を位置の基準にする子孫は含めず、`escaped` に残す。
	fn visit(&mut self, id: NodeId) -> Bounds {
		let tree = self.tree;
		let node = &tree.nodes[&id];
		let (style, layout) = (&node.style, &node.layout);
		let frame = Rect::new(0.0, 0.0, layout.rect.width, layout.rect.height);

		// 他の要素が動いても、配置済みの単純な行には変形も枠を抜ける子孫もない。
		// 中の extent は前回のまま、両軸を切り抜く枠そのものの変形だけを親へ返す。
		if style.layout.scrolls() && tree.simple_rows(id).is_some() {
			return self.transformed(id, Bounds::new(frame));
		}

		let padding_box = Bounds::new(frame.inset(style.layout.border_insets()));
		let first = self.escaped.len();
		let scrolls = style.layout.scrolls() || Some(id) == tree.root;
		let [from_right, from_bottom] = starts_at_end(style);
		let mut content = text_bounds(node);
		let mut add = |bounds: Bounds| {
			let outside_x = match from_right {
				true => bounds.left >= padding_box.right,
				false => bounds.right <= padding_box.left,
			};
			let outside_y = match from_bottom {
				true => bounds.top >= padding_box.bottom,
				false => bounds.bottom <= padding_box.top,
			};

			// 始まりより手前へ完全に外れたものは、スクロールしても見えない。
			if scrolls && (outside_x || outside_y) {
				return;
			}

			content = Some(content.map_or(bounds, |content| content.union(bounds)));
		};

		for child in &node.children {
			let Some(inner) = tree.get(*child) else {
				continue;
			};

			if inner.element().is_none() || inner.style.layout.display == Display::None {
				continue;
			}

			let at = position(inner);
			let start = self.escaped.len();
			let bounds = self.visit(*child).offset(at);

			for escaped in &mut self.escaped[start..] {
				escaped.bounds = escaped.bounds.offset(at);
			}

			match Basis::of(tree, *child) {
				Some(basis) => self.escaped.push(Escaped { basis, bounds }),
				None => add(bounds),
			}
		}

		let mut index = first;

		while index < self.escaped.len() {
			match self.escaped[index].basis.accepts(node) {
				true => add(self.escaped.swap_remove(index).bounds),
				false => index += 1,
			}
		}

		if scrolls {
			let [top, right, bottom, left] = layout.padding;
			let flow = Bounds {
				left: layout.flow.left - left,
				top: layout.flow.top - top,
				right: layout.flow.right + right,
				bottom: layout.flow.bottom + bottom,
			};
			let mut extent = content.map_or(flow, |content| content.union(flow));

			extent = extent.union(padding_box);

			// 始まりより手前は見せない。
			match from_right {
				true => extent.right = padding_box.right,
				false => extent.left = padding_box.left,
			}

			match from_bottom {
				true => extent.bottom = padding_box.bottom,
				false => extent.top = padding_box.top,
			}

			self.extents.push((id, extent));
		}

		let shown = content.and_then(|all| all.clip(padding_box, style.layout.clip_axes()));
		let whole = shown.map_or(Bounds::new(frame), |shown| shown.union(Bounds::new(frame)));

		self.transformed(id, whole)
	}

	/// 要素の変形で、外側に届く範囲を求める。
	fn transformed(&self, id: NodeId, whole: Bounds) -> Bounds {
		let node = &self.tree.nodes[&id];
		match counts_transform(node, &node.style) {
			true => whole.transform(&projection(self.tree, id)),
			false => whole,
		}
	}
}

/// 親の枠の左上から見た位置を返す。`position: sticky` は、ずらす前の位置を使う。
fn position(node: &Node) -> Point {
	let rect = node.layout.rect;

	node.layout.stuck.map_or(
		Point {
			x: rect.x,
			y: rect.y,
		},
		|stuck| stuck.base(rect),
	)
}

/// 自分の文字が占める範囲を返す。
fn text_bounds(node: &Node) -> Option<Bounds> {
	let runs = node.layout.runs.iter().map(|run| {
		let shown = run.shown.as_ref().map(|shown| shown.size());
		let width = shown.map_or(0.0, |size| size.width).max(run.rect.width);

		Bounds::new(Rect { width, ..run.rect })
	});

	runs.reduce(Bounds::union)
}
