//! 切り抜く範囲の外にある要素を、描く前に見分ける。
//!
//! 中身は親の枠からどの向きにもはみ出せるので、枠が範囲の外でも子孫まで調べる。

use ruvo_platform::{NodeId, Point, Rect, Size, Transform};

use super::depth::has_depth;
use super::stacking::{Stacking, is_fixed_to_screen};
use crate::css::style::{Display, PaintStyle};
use crate::tree::{Node, Tree};

/// 調べている範囲。
struct Search<'a> {
	tree: &'a Tree,
	stacking: &'a Stacking<'a>,
	clip: Rect,
	/// OS の表示を重ねる要素は、範囲の外にあっても描く。
	keeps_surfaces: bool,
}

/// 枠の左上を `at` に置いた要素か子孫が、`clip` に少しでも入りうるかを返す。
///
/// `keeps_surfaces` なら、OS の表示を重ねる要素とその祖先は、範囲の外でも真にする。描くのを省くと、
/// プレビューの枠などが作り直され、中の状態が失われる。
///
/// 縦横を切り抜く要素の中は、切り抜きの及ばない子孫があるときだけ調べる。入るとわかった要素の子孫は続けて調べ直さないので、
/// 1回の描画で同じ要素を何度も調べることはない。
pub(super) fn may_show(
	tree: &Tree,
	stacking: &Stacking<'_>,
	id: NodeId,
	at: Point,
	clip: Rect,
	keeps_surfaces: bool,
) -> bool {
	let search = Search {
		tree,
		stacking,
		clip,
		keeps_surfaces,
	};

	search.reaches(id, Transform::translate(at.x, at.y), 0.0)
}

impl Search<'_> {
	/// 要素か子孫が範囲に入りうるかを返す。`place` は枠の左上を原点とする座標から、範囲の座標への
	/// 変形。`blur` は祖先の `filter` で広がる、範囲の座標での長さ。
	fn reaches(&self, id: NodeId, place: Transform, blur: f32) -> bool {
		let node = &self.tree.nodes[&id];
		let (style, layout) = (&node.style, &node.layout);

		if style.layout.display == Display::None || style.paint.opacity <= 0.0 {
			return false;
		}

		// 奥行きのある変形では、投影した位置を調べず、いつも描く。
		if has_depth(self.tree, id) {
			return true;
		}

		if self.keeps_surfaces && has_surface(node) {
			return true;
		}

		// 調べている切り抜きが、中の要素には及ばないことがある。
		if self.stacking.is_leaky(id) {
			return true;
		}

		let Rect { width, height, .. } = layout.rect;
		let place = match style.paint.has_transform() {
			true => {
				let own = style.paint.flat_matrix(width, height);

				place.then_inner(&own.unwrap_or_default())
			}
			false => place,
		};
		let spread: f32 = (style.paint.filter.iter())
			.map(|filter| filter.spread())
			.sum();
		let blur = blur + spread * stretch_of(&place);
		let reach = spill(&style.paint);
		let own = Rect::new(-reach, -reach, width + 2.0 * reach, height + 2.0 * reach);

		if self.overlaps(own, &place, blur) {
			return true;
		}

		let is_closed = style.layout.clip_axes() == [true; 2] && !self.stacking.is_passed(id);

		if is_closed && !self.keeps_surfaces {
			return false;
		}

		let in_run = layout.runs.iter().any(|run| {
			let shown = run
				.shown
				.as_ref()
				.map_or(Size::default(), |shown| shown.size());
			let rect = Rect {
				width: run.rect.width.max(shown.width),
				height: run.rect.height.max(shown.height),
				..run.rect
			};
			// 文中の要素の余白と影は、行の上下へはみ出す。
			let spills = run.boxes.iter().filter_map(|item| {
				let style = &self.tree.get(item.id)?.style;
				let layout = &style.layout;
				let edge = |side: usize| {
					layout.padding[side].resolve(run.rect.width) + layout.border[side]
				};

				Some(spill(&style.paint) + edge(0).max(edge(2)))
			});
			// 文字の影も、行の外へはみ出す。
			let shadows = (run.paragraph.spans.iter())
				.flat_map(|span| &span.style.shadows)
				.map(|shadow| shadow.blur * 1.5 + shadow.x.abs().max(shadow.y.abs()));
			let by = spills.chain(shadows).fold(0.0, f32::max);
			let rect = Rect::new(
				rect.x - by,
				rect.y - by,
				rect.width + by * 2.0,
				rect.height + by * 2.0,
			);

			self.overlaps(rect, &place, blur)
		});

		in_run
			|| node.children.iter().any(|child| {
				let inner = &self.tree.nodes[child];
				let rect = inner.layout.rect;

				// 画面に固定した要素は、切り抜きと関係なく見え、この要素の中で描くこともある。
				inner.element().is_some()
					&& (is_fixed_to_screen(self.tree, *child)
						|| self.reaches(
							*child,
							place.then_inner(&Transform::translate(rect.x, rect.y)),
							blur,
						))
			})
	}

	/// 変形した四角形を囲む範囲が、切り抜く範囲と重なるかを返す。計算できない位置には描けない。
	fn overlaps(&self, rect: Rect, place: &Transform, blur: f32) -> bool {
		let corners = [
			(rect.x, rect.y),
			(rect.right(), rect.y),
			(rect.x, rect.bottom()),
			(rect.right(), rect.bottom()),
		]
		.map(|(x, y)| place.apply(Point { x, y }));

		if corners.iter().any(|at| at.x.is_nan() || at.y.is_nan()) {
			return false;
		}

		let low = |of: fn(&Point) -> f32| corners.iter().map(of).fold(f32::INFINITY, f32::min);
		let high = |of: fn(&Point) -> f32| corners.iter().map(of).fold(f32::NEG_INFINITY, f32::max);

		low(|at| at.x) - blur < self.clip.right()
			&& high(|at| at.x) + blur > self.clip.x
			&& low(|at| at.y) - blur < self.clip.bottom()
			&& high(|at| at.y) + blur > self.clip.y
	}
}

/// OS の表示を重ねる要素か、入力中の状態を持つ要素かを返す。
fn has_surface(node: &Node) -> bool {
	matches!(node.tag(), "input" | "textarea" | "video" | "native")
		|| node.element().is_some_and(|element| {
			element.text("data-glass").is_some() || element.text("data-control").is_some()
		})
}

/// 影と輪郭が枠の外へ広がる、最大の長さを返す。
fn spill(paint: &PaintStyle) -> f32 {
	paint
		.shadows
		.iter()
		.map(|s| s.blur + s.spread.abs() + s.x.abs().max(s.y.abs()))
		.chain(paint.outline.map(|outline| outline.width + outline.offset))
		.fold(0.0, f32::max)
}

/// 長さが、変形でどこまで伸びうるかを返す。
fn stretch_of(place: &Transform) -> f32 {
	let [a, b, c, d, _, _] = place.0;

	(a.abs() + c.abs()).max(b.abs() + d.abs())
}
