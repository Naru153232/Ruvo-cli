//! 画面の主なスクロールを、ホストの標準のスクロールに任せる。
//!
//! ホストは、主なスクロールの中身を上下に余分を付けて1枚に描き、OS やブラウザのスクロールの中に
//! 置く。余分の中を動く間は描き直さない。見た目が変わらないと言える画面だけを対象にし、
//! それ以外は Engine がスクロールする。

use ruvo_platform::{Color, JsEngine, NodeId, Platform, Point, Rect, Scene, TextSystem, Transform};
use serde_json::json;

use super::options;
use crate::containing::scrollers;
use crate::css::length::Length;
use crate::css::style::{Display, Overflow};
use crate::engine::Engine;
use crate::hit::{hit, scroll_range};
use crate::paint::boxes::clip_shape;
use crate::paint::stacking::is_fixed_to_screen;
use crate::paint::{fixed_origin, paint_page, snapped_rect};
use crate::tree::Tree;

#[cfg(test)]
mod tests;

/// 画面の面積のうち、これ以上を占めるスクロールだけを任せる。
const MAIN_AREA: f32 = 0.4;

/// 枠の位置の比較で許すずれ。
const SLACK: f32 = 0.5;

/// RGBA8 の中身は最大 32 MiB、そのうち余白は上下合わせて最大 4 MiB とする。
pub(crate) const MAX_CONTENT_PIXELS: f32 = 8.0 * 1024.0 * 1024.0;
const MAX_MARGIN_PIXELS: f32 = 512.0 * 1024.0;

/// 余白を物理画素の整数倍に揃える。すぐに描き直すほど余白が狭くなる画面では別面を使わない。
fn scroll_margin(rect: Rect, scale: f32) -> Option<f32> {
	let width = (rect.width * scale).ceil();
	let height = (rect.height * scale).ceil();

	if !(width > 0.0 && height > 0.0) {
		return None;
	}

	let remaining = (MAX_CONTENT_PIXELS / width).floor() - height;
	let margin = (height * 0.5)
		.ceil()
		.min((MAX_MARGIN_PIXELS / width).floor())
		.min((remaining * 0.5).floor());

	(margin >= height / 32.0).then_some(margin / scale)
}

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
	/// 上下それぞれに描く余白。物理画素数に応じて上限を設ける。
	pub margin: f32,
	/// 中身の下に敷く色。
	pub background: Color,
}

/// スクロールや固定表示の候補を探す。非表示の中と、固定も内側のスクロールもない行は除く。
fn subtree(tree: &Tree, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
	let mut stack = vec![id];

	std::iter::from_fn(move || {
		while let Some(id) = stack.pop() {
			let Some(node) = tree.get(id) else {
				continue;
			};

			if node.element().is_none() || node.style.layout.display == Display::None {
				continue;
			}

			if tree.simple_rows(id).is_none() {
				stack.extend(node.children.iter().copied());
			}
			return Some(id);
		}

		None
	})
}

/// 枠自身かその子孫で、途中で非表示になっていないかを調べる。
fn inside(tree: &Tree, root: NodeId, child: NodeId) -> bool {
	tree.path(child)
		.take_while(|id| {
			let node = &tree.nodes[id];

			node.element().is_some() && node.style.layout.display != Display::None
		})
		.any(|id| id == root)
}

/// この枠の中で OS の表示を重ねる候補を返す。
fn surfaces(tree: &Tree, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
	tree.surfaces
		.iter()
		.copied()
		.filter(move |&child| inside(tree, root, child))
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
		true => node
			.style
			.paint
			.flat_matrix(width, height)
			.unwrap_or_default(),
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

/// 通常描画と同じく親の原点から順に枠を丸め、画面と祖先の切り抜きに収まるか確かめる。
fn page_rect(tree: &Tree, id: NodeId, screen: Rect, scale: f32) -> Option<Rect> {
	let path: Vec<_> = tree.path(id).collect();
	let mut visible = snapped_rect(screen, scale);
	let mut rect = Rect::default();

	for &ancestor in path.iter().rev() {
		let node = &tree.nodes[&ancestor];
		let paint = &node.style.paint;
		let changes = node.style.text.hidden
			|| paint.radius != [[Length::ZERO; 2]; 4]
			|| paint.holds_fixed()
			|| paint.opacity < 1.0
			|| paint.clip_path.is_some()
			|| paint.mask.is_some();

		if changes || (ancestor != id && node.layout.scroll != Point::default()) {
			return None;
		}

		let place = node.layout.rect;
		let frame = if is_fixed_to_screen(tree, ancestor) {
			let at = fixed_origin(tree, ancestor);

			Rect::new(at.x, at.y, place.width, place.height)
		} else {
			place.offset(rect.x, rect.y)
		};

		rect = snapped_rect(frame, scale);

		if ancestor != id && node.style.clips() {
			let clip = clip_shape(&node.style, rect)?;

			visible = visible.intersect(&clip.rect);
		}
	}

	(rect.x >= visible.x
		&& rect.y >= visible.y
		&& rect.right() <= visible.right()
		&& rect.bottom() <= visible.bottom())
	.then_some(rect)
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
		let page = self.scroll_page()?;

		// ブラウザは触れた時点で縦スクロールを許すか決める。つまみを引き始めてから
		// 切り替えると操作が取り消されるので、一覧の中では最初から Engine が指を受ける。
		let custom = self.viewport.touch
			&& self
				.tree
				.vertical_drags
				.iter()
				.any(|&child| inside(&self.tree, page.id, child));

		(!custom).then_some(page)
	}

	/// 入力を誰が扱うかにかかわらず、描いた中身をずらして見せられる枠を返す。
	pub(crate) fn scroll_page(&self) -> Option<NativePage> {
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
			.filter(|id| {
				let style = &self.tree.nodes[id].style;

				style.layout.overflow_y == Overflow::Scroll
					&& !style.text.hidden
					&& area(id) >= smallest
					&& scroll_range(&self.tree, *id, &self.viewport).max.y > 0.0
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

		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);
		let rect = page_rect(tree, id, screen, self.viewport.scale)?;

		for child in subtree(tree, id).skip(1) {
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
			!tree.path(other).any(|ancestor| ancestor == id)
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
			margin: scroll_margin(rect, self.viewport.scale)?,
			background: backdrop_color(tree, id)?,
		})
	}

	/// 中に、OS の表示を重ねる要素があるかを返す。
	pub(crate) fn holds_surface(&self, id: NodeId) -> bool {
		surfaces(&self.tree, id).next().is_some()
	}

	/// ホストに任せた要素を覚える。Engine は、その要素を指で動かさず、スクロールバーも描かない。
	pub fn set_native_scroll(&mut self, id: Option<NodeId>) {
		self.native = id;
	}

	/// 任せた要素の中身を、上下に `margin` の余分を付けて描く。
	pub fn native_scene(&mut self, page: NativePage, margin: f32) -> Option<Scene> {
		let now = self.platform.now();

		paint_page(self.painter(now, Vec::new()), page, margin)
	}

	/// ホストのスクロールが動いたので、位置を合わせる。描き直しは頼まない。
	pub fn native_scroll_to(&mut self, top: f32) {
		let Some(id) = self.native.filter(|id| self.tree.get(*id).is_some()) else {
			return;
		};
		// 末尾でブラウザが返す端数や、更新の直前の古いスクロール位置を範囲に収める。
		let max = scroll_range(&self.tree, id, &self.viewport).max.y;
		let top = top.max(0.0).min(max);
		let Some(node) = self.tree.get_mut(id) else {
			return;
		};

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

		let mut inside = true;

		for id in scrollers(&self.tree, target) {
			// 任せた枠より外側でも、最初に余りを止める要素までは調べる。
			if self.contains_scroll(id, delta) {
				return Some(id) != self.native;
			}

			if Some(id) == self.native {
				inside = false;
			}

			if inside && self.scroll_step(id, delta).0 != self.tree.nodes[&id].layout.scroll {
				return true;
			}
		}

		false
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

		surfaces(&self.tree, id).any(|child| {
			let node = &self.tree.nodes[&child];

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
