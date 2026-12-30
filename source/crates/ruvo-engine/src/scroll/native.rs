//! 画面の主なスクロールを、ホストの標準のスクロールに任せる。
//!
//! ホストは、主なスクロールの中身を上下に余分を付けて1枚に描き、OS やブラウザのスクロールの中に
//! 置く。余分の中を動く間は描き直さない。見た目が変わらないと言える画面だけを対象にし、
//! それ以外は Engine がスクロールする。

use ruvo_platform::{
	Color, JsEngine, NodeId, Platform, Point, Rect, Scene, TextSystem, Transform,
};
use serde_json::json;

use super::options;
use crate::css::style::{Display, Overflow};
use crate::engine::Engine;
use crate::hit::{hit, scroll_range};
use crate::paint::stacking::is_fixed_to_screen;
use crate::paint::{fixed_origin, paint_subtree};
use crate::tree::{Node, Tree};

/// 画面の面積のうち、これ以上を占めるスクロールだけを任せる。
const MAIN_AREA: f32 = 0.4;

/// 枠の位置の比較で許すずれ。
const SLACK: f32 = 0.5;

/// ホストのスクロールに任せる要素。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NativePage {
	pub id: NodeId,
	/// 画面の中の枠。
	pub rect: Rect,
	/// 今のスクロール位置。
	pub top: f32,
	/// 中身全体の高さ。
	pub height: f32,
	/// 中身の下に敷く色。
	pub background: Color,
}

/// 要素と、その子孫を返す。`display: none` の中は含めない。
fn subtree(tree: &Tree, id: NodeId) -> Vec<NodeId> {
	let mut found = Vec::new();
	let mut stack = vec![id];

	while let Some(id) = stack.pop() {
		let Some(node) = tree.get(id) else {
			continue;
		};

		if node.element().is_none() || node.style.layout.display == Display::None {
			continue;
		}

		found.push(id);
		stack.extend(node.children.iter().copied());
	}

	found
}

/// OS の表示を重ねる要素かを返す。位置が描くときに決まる。
fn has_surface(node: &Node) -> bool {
	matches!(node.tag(), "video" | "native")
		|| node.element().is_some_and(|element| {
			element.text("data-glass").is_some() || element.text("data-control").is_some()
		})
}

/// 見えている要素の、画面の中の枠。
fn shown_rect(tree: &Tree, id: NodeId) -> Option<Rect> {
	let node = tree.get(id)?;
	let hidden = node.style.text.hidden || node.style.paint.opacity <= 0.0;
	let gone = (tree.path(id)).any(|id| tree.nodes[&id].style.layout.display == Display::None);

	if hidden || gone || !tree.is_shown(id) {
		return None;
	}

	let at = fixed_origin(tree, id);
	let (width, height) = (node.layout.rect.width, node.layout.rect.height);
	let own = match node.style.paint.has_transform() {
		true => node.style.paint.flat_matrix(width, height).unwrap_or_default(),
		false => Transform::default(),
	};
	let start = own.apply(Point::default());
	let end = own.apply(Point {
		x: width,
		y: height,
	});

	Some(Rect::new(
		at.x + start.x.min(end.x),
		at.y + start.y.min(end.y),
		(end.x - start.x).abs(),
		(end.y - start.y).abs(),
	))
}

/// 2つの枠が、面積を持って重なるかを返す。
fn overlaps(a: Rect, b: Rect) -> bool {
	a.x + SLACK < b.right()
		&& b.x + SLACK < a.right()
		&& a.y + SLACK < b.bottom()
		&& b.y + SLACK < a.bottom()
}

/// 要素の下に見える色。画像や半透明の背景があれば、同じ見た目を作れないので `None`。
fn backdrop_color(tree: &Tree, id: NodeId) -> Option<Color> {
	for id in tree.path(id) {
		let paint = &tree.nodes[&id].style.paint;

		if paint.has_background_image() {
			return None;
		}

		if paint.background.a >= 1.0 {
			return Some(paint.background);
		}

		if paint.background.a > 0.0 {
			return None;
		}
	}

	Some(Color::WHITE)
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// ホストの標準のスクロールに任せられる、画面の主なスクロールを返す。
	pub fn native_page(&self) -> Option<NativePage> {
		// 動きの途中やモーダルがある間は、Engine がまとめて描く。
		if !self.tree.moving.is_empty() || !self.tree.modals.is_empty() {
			return None;
		}

		let area = |id: &NodeId| {
			let rect = self.tree.nodes[id].layout.rect;

			rect.width * rect.height
		};
		let smallest = self.viewport.width * self.viewport.height * MAIN_AREA;

		subtree(&self.tree, self.tree.root?)
			.into_iter()
			.filter(|id| {
				let style = &self.tree.nodes[id].style.layout;

				style.overflow_y == Overflow::Scroll && area(id) >= smallest
			})
			.max_by(|a, b| area(a).total_cmp(&area(b)))
			.and_then(|id| self.page_of(id))
	}

	/// 要素を任せられれば、その情報を返す。
	fn page_of(&self, id: NodeId) -> Option<NativePage> {
		let tree = &self.tree;
		let node = tree.get(id)?;
		let range = scroll_range(tree, id, &self.viewport);
		let upright = range.min.y == 0.0 && range.max.y > 0.0;
		let sideways = range.min.x != 0.0 || range.max.x != 0.0;

		if !upright || sideways || node.is_text_field() {
			return None;
		}

		if !options::enabled(tree, id) || options::snap(tree, id).is_some() {
			return None;
		}

		let paint = &node.style.paint;
		let border = node.style.layout.border_insets();

		if !paint.shadows.is_empty()
			|| [border.top, border.right, border.bottom, border.left] != [0.0; 4]
		{
			return None;
		}

		// 祖先の変形、半透明、切り抜き、スクロールは、別の面に再現できない。
		for ancestor in tree.path(id) {
			let node = &tree.nodes[&ancestor];
			let paint = &node.style.paint;
			let changes = paint.holds_fixed()
				|| paint.opacity < 1.0
				|| paint.clip_path.is_some()
				|| paint.mask.is_some();

			if changes || (ancestor != id && node.layout.scroll != Point::default()) {
				return None;
			}
		}

		let at = fixed_origin(tree, id);
		let rect = Rect::new(at.x, at.y, node.layout.rect.width, node.layout.rect.height);

		if rect.x < -SLACK
			|| rect.y < -SLACK
			|| rect.right() > self.viewport.width + SLACK
			|| rect.bottom() > self.viewport.height + SLACK
		{
			return None;
		}

		let inside = subtree(tree, id);

		for child in inside.iter().copied().filter(|child| *child != id) {
			let node = &tree.nodes[&child];

			if tree.sticky.contains(&child) || is_fixed_to_screen(tree, child) {
				return None;
			}

			// 指では内側の縦のスクロールを先に動かせないので、Engine に任せる。
			if self.viewport.touch
				&& node.style.layout.overflow_y == Overflow::Scroll
				&& scroll_range(tree, child, &self.viewport).max.y > 0.0
			{
				return None;
			}
		}

		// 手前に重なる要素は、ホストのスクロールの下に隠れてしまう。
		let covered = tree.out_of_flow.iter().copied().any(|other| {
			!inside.contains(&other)
				&& !tree.path(id).any(|ancestor| ancestor == other)
				&& shown_rect(tree, other).is_some_and(|other| overlaps(other, rect))
		});

		if covered {
			return None;
		}

		Some(NativePage {
			id,
			rect,
			top: node.layout.scroll.y,
			height: rect.height + range.max.y,
			background: backdrop_color(tree, id)?,
		})
	}

	/// ホストに任せた要素を覚える。Engine は、その要素を指で動かさず、スクロールバーも描かない。
	pub fn set_native_scroll(&mut self, id: Option<NodeId>) {
		self.native = id;
	}

	/// 任せた要素の中身を、上下に `margin` の余分を付けて描く。
	pub fn native_scene(&mut self, page: NativePage, margin: f32) -> Option<Scene> {
		let now = self.platform.now();
		let node = self.tree.nodes.get_mut(&page.id)?;
		let (rect, scroll) = (node.layout.rect, node.layout.scroll);

		// 枠を上下に広げ、同じだけ戻してスクロールすると、中身の位置は変わらずに余分が描ける。
		node.layout.rect.y -= margin;
		node.layout.rect.height += margin * 2.0;
		node.layout.scroll.y -= margin;

		let mut painter = self.painter(now, Vec::new());

		painter.stacking.force_context(page.id);

		let scene = paint_subtree(painter, page.id);

		if let Some(node) = self.tree.nodes.get_mut(&page.id) {
			(node.layout.rect, node.layout.scroll) = (rect, scroll);
		}

		scene.map(|mut scene| {
			scene.background = page.background;
			scene
		})
	}

	/// ホストのスクロールが動いたので、位置を合わせる。描き直しは頼まない。
	pub fn native_scroll_to(&mut self, top: f32) {
		let Some(id) = self.native else {
			return;
		};
		let Some(node) = self.tree.get_mut(id) else {
			return;
		};
		let top = top.max(0.0);

		if node.layout.scroll.y == top {
			return;
		}

		node.layout.scroll.y = top;

		let left = node.layout.scroll.x;

		self.scrolled = true;
		self.emit(id, "scroll", json!({ "left": left, "top": top }));
		self.settle();
	}

	/// ホイールを、ホストではなく Engine が受けるかを返す。内側に動かせる要素があるときは真。
	pub fn native_wheel(&self, point: Point, delta: Point) -> bool {
		let Some(target) = hit(&self.tree, point) else {
			return false;
		};

		let chain = self.scroll_chain(target, delta);
		// 余りを渡さない内側の要素の上では、端に着いていてもページを動かさない。
		let held = self.holds_scroll(target, delta) && chain.last().copied() != self.native;

		held || (chain.into_iter())
			.take_while(|id| Some(*id) != self.native)
			.any(|id| self.scroll_step(id, delta).0 != self.tree.nodes[&id].layout.scroll)
	}

	/// 任せた要素の見えている範囲に、OS の表示を重ねる要素があるかを返す。
	/// あるときは、スクロールのたびに全体を描き直して位置を合わせる。
	pub fn native_surface_visible(&self) -> bool {
		let Some((id, view)) = self.native.and_then(|id| {
			let node = self.tree.get(id)?;

			Some((id, node.layout.rect.height))
		}) else {
			return false;
		};

		subtree(&self.tree, id).into_iter().any(|child| {
			let node = &self.tree.nodes[&child];

			if !has_surface(node) {
				return false;
			}

			// スクロールする祖先の位置を引いて、任せた枠の上端からの位置にする。
			let top: f32 = (self.tree.path(child))
				.take_while(|step| *step != id)
				.map(|step| {
					let node = &self.tree.nodes[&step];
					let parent = node.parent.and_then(|parent| self.tree.get(parent));

					node.layout.rect.y - parent.map_or(0.0, |parent| parent.layout.scroll.y)
				})
				.sum();

			// 次の通知までに入ってくる分も見る。
			top < view * 1.5 && top + node.layout.rect.height > view * -0.5
		})
	}
}
