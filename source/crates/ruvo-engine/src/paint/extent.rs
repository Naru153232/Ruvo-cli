//! 描画命令が塗る範囲を見積もる。

use ruvo_platform::{Command, PathSegment, Point, Projection, Rect, Transform, VectorPath};

use super::overlay::bounds;

/// 点を囲む四角形。
fn around(points: impl Iterator<Item = Point>) -> Rect {
	let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
	let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);

	for point in points {
		left = left.min(point.x);
		top = top.min(point.y);
		right = right.max(point.x);
		bottom = bottom.max(point.y);
	}

	Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

/// 線と曲線の制御点を囲む四角形を、`reach` だけ広げる。
fn path_bounds(path: &VectorPath, reach: f32) -> Rect {
	let rect = around(path.0.iter().flat_map(|segment| {
		let points = match *segment {
			PathSegment::Move(a) | PathSegment::Line(a) => [Some(a), None, None],
			PathSegment::Quad(a, b) => [Some(a), Some(b), None],
			PathSegment::Cubic(a, b, c) => [Some(a), Some(b), Some(c)],
			PathSegment::Close => [None, None, None],
		};

		points.into_iter().flatten()
	}));

	Rect::new(
		rect.x - reach,
		rect.y - reach,
		rect.width + reach * 2.0,
		rect.height + reach * 2.0,
	)
}

/// 描く命令が塗る範囲を、おおよそ返す。影は、ぼかしを含めない。
pub(super) fn drawn(command: &Command) -> Option<Rect> {
	Some(match command {
		Command::Fill { shape, .. }
		| Command::Shadow { shape, .. }
		| Command::Backdrop { shape, .. } => shape.rect,
		Command::Ring { outer, .. } => outer.rect,
		Command::Quad { points, .. } => around(points.iter().copied()),
		Command::Path { path, .. } => path_bounds(path, 0.0),
		Command::Stroke { path, stroke, .. } => path_bounds(path, stroke.width),
		Command::Glyphs(run) => {
			let size = run.font_size;
			let rect = around(run.glyphs.iter().map(|glyph| Point {
				x: glyph.x,
				y: glyph.y,
			}));

			Rect::new(rect.x, rect.y - size, rect.width + size, size * 1.5)
		}
		Command::Text(run) => {
			let size = run.style.size;
			let width = size * run.text.chars().count() as f32;

			Rect::new(run.origin.x, run.origin.y - size, width, size * 1.5)
		}
		Command::Image { clip, .. } => clip.rect,
		Command::PushClip(_)
		| Command::PopClip
		| Command::PushOpacity(_)
		| Command::PopOpacity
		| Command::PushFilter(_)
		| Command::PopFilter
		| Command::PushTransform(_)
		| Command::PopTransform
		| Command::PushProjection { .. }
		| Command::PopProjection => return None,
	})
}

/// 2つの範囲を含む範囲を返す。大きさのない範囲は数えない。
fn joined(a: Rect, b: Rect) -> Rect {
	let is_empty = |rect: &Rect| rect.width <= 0.0 || rect.height <= 0.0;

	if is_empty(&a) {
		return b;
	}

	if is_empty(&b) {
		return a;
	}

	let (x, y) = (a.x.min(b.x), a.y.min(b.y));

	Rect::new(
		x,
		y,
		a.right().max(b.right()) - x,
		a.bottom().max(b.bottom()) - y,
	)
}

/// 命令の並びが塗る範囲を、影と効果の広がりも含めて返す。実際より広いことはあるが、狭くはならない。
pub(super) fn extent(commands: &[Command]) -> Rect {
	let mut whole = Rect::default();
	let mut transforms: Vec<Projection> = vec![Transform::IDENTITY.into()];
	let mut clips: Vec<Rect> = Vec::new();
	// 閉じていない効果が広げる長さ。
	let mut spreads = vec![0.0];

	for command in commands {
		let transform = transforms[transforms.len() - 1];

		match command {
			Command::PushTransform(inner) => {
				transforms.push(transform.then_inner(&(*inner).into()));
			}
			Command::PushProjection { matrix, .. } => {
				transforms.push(transform.then_inner(matrix));
			}
			Command::PopTransform | Command::PopProjection if transforms.len() > 1 => {
				transforms.pop();
			}
			Command::PushClip(shape) => {
				let rect = bounds(&transform, shape.rect);

				clips.push(clips.last().map_or(rect, |outer| outer.intersect(&rect)));
			}
			Command::PopClip => {
				clips.pop();
			}
			Command::PushFilter(filters) => {
				let spread: f32 = filters.iter().map(|filter| filter.spread()).sum();

				spreads.push(spreads[spreads.len() - 1] + spread);
			}
			Command::PopFilter if spreads.len() > 1 => {
				spreads.pop();
			}
			command => {
				let Some(rect) = drawn(command) else {
					continue;
				};
				let by = spreads[spreads.len() - 1]
					+ match command {
						Command::Shadow { blur, .. } => blur * 1.5 + 1.0,
						Command::Glyphs(run) => run.font_size * 0.5,
						Command::Text(run) => run.style.size * 0.5,
						_ => 0.0,
					};
				let wide = Rect::new(
					rect.x - by,
					rect.y - by,
					rect.width + by * 2.0,
					rect.height + by * 2.0,
				);
				let rect = bounds(&transform, wide);
				let rect = clips.last().map_or(rect, |clip| clip.intersect(&rect));

				whole = joined(whole, rect);
			}
		}
	}

	whole
}
