//! `clip-path` の形を要素の位置に合わせる。描画と当たり判定で同じ形を使う。

use std::sync::Arc;

use ruvo_platform::{
	Command, FillRule, Insets, PathSegment, Point, Rect, RoundedRect, Size, VectorPath,
};

use super::Painter;
use super::boxes::{content_shape, inner_shape, inset, outer_shape};
use crate::css::clip_path::{ClipPath, Shape, ShapeBox, ShapeRadius};
use crate::css::style::Style;
use crate::css::value::Length;
use crate::tree::Node;

/// 当たり判定で、曲線1本を直線に分ける数。
const CURVE_STEPS: u8 = 16;

/// 位置と大きさの決まった、切り抜く形。
pub enum Outline {
	Rounded(RoundedRect),
	Path(Arc<VectorPath>, FillRule),
}

impl Outline {
	/// 要素の `clip-path` を求める。`rect` は、使う座標での要素の枠。指定がなければ `None`。
	pub fn new(node: &Node, style: &Style, rect: Rect) -> Option<Self> {
		let ClipPath { shape, area } = style.paint.clip_path.as_deref()?;
		let base = base_shape(node, style, rect, *area);
		let Rect {
			x,
			y,
			width,
			height,
		} = base.rect;
		let place = |[across, down]: [Length; 2]| Point {
			x: x + across.resolve(width),
			y: y + down.resolve(height),
		};

		Some(match shape {
			Shape::Whole => Self::Rounded(base),
			Shape::Inset { sides, radii } => {
				let [top, right, bottom, left] = *sides;
				let by = Insets {
					top: top.resolve(height),
					right: right.resolve(width),
					bottom: bottom.resolve(height),
					left: left.resolve(width),
				};
				let radii = radii.map(|[across, down]| Size {
					width: across.resolve(width).max(0.0),
					height: down.resolve(height).max(0.0),
				});
				let rect = base.rect.inset(by);

				Self::Rounded(RoundedRect { rect, radii }.fitted())
			}
			Shape::Circle { radius, at } => {
				let center = place(*at);
				let (across, down) = (reach(center.x - x, width), reach(center.y - y, height));
				let radius = match radius {
					// 割合は、縦横の長さをならした値が基準。
					ShapeRadius::Length(length) => {
						length.resolve(width.hypot(height) / std::f32::consts::SQRT_2)
					}
					ShapeRadius::Closest => across.0.min(down.0),
					ShapeRadius::Farthest => across.1.max(down.1),
				};

				Self::Rounded(ellipse(center, radius, radius))
			}
			Shape::Ellipse { radii, at } => {
				let center = place(*at);
				let radius = |radius: ShapeRadius, at: f32, length: f32| match radius {
					ShapeRadius::Length(value) => value.resolve(length),
					ShapeRadius::Closest => reach(at, length).0,
					ShapeRadius::Farthest => reach(at, length).1,
				};

				Self::Rounded(ellipse(
					center,
					radius(radii[0], center.x - x, width),
					radius(radii[1], center.y - y, height),
				))
			}
			Shape::Polygon { rule, points } => {
				let mut path: Vec<PathSegment> = Vec::with_capacity(points.len() + 1);

				for (index, point) in points.iter().enumerate() {
					path.push(match index {
						0 => PathSegment::Move(place(*point)),
						_ => PathSegment::Line(place(*point)),
					});
				}

				path.push(PathSegment::Close);
				Self::Path(Arc::new(VectorPath(path)), *rule)
			}
			// 何も囲まないパスでは、すべてを隠す。
			Shape::Path { path, .. } if path.0.is_empty() => {
				Self::Rounded(Rect::new(x, y, 0.0, 0.0).into())
			}
			Shape::Path { rule, path } => Self::Path(Arc::new(moved(path, x, y)), *rule),
		})
	}

	/// 点を含むかを返す。
	pub fn contains(&self, point: Point) -> bool {
		match self {
			Self::Rounded(shape) => shape.contains(point),
			Self::Path(path, rule) => {
				let winding = winding(path, point);

				match rule {
					FillRule::NonZero => winding != 0,
					FillRule::EvenOdd => winding % 2 != 0,
				}
			}
		}
	}

	/// 形を囲む四角形を返す。
	fn bounds(&self) -> Rect {
		match self {
			Self::Rounded(shape) => shape.rect,
			Self::Path(path, _) => super::extent::path_bounds(path, 0.0),
		}
	}
}

impl Painter<'_> {
	/// `clip-path` の切り抜きを始める。始めたら真を返し、呼んだ側が `PopClip` で終える。
	pub(super) fn begin_clip_path(&mut self, node: &Node, style: &Style, rect: Rect) -> bool {
		let Some(outline) = Outline::new(node, style, rect) else {
			return false;
		};

		self.overlays.push_clip(outline.bounds());
		self.commands.push(match outline {
			Outline::Rounded(shape) => Command::PushClip(shape),
			Outline::Path(path, rule) => Command::PushClipPath { path, rule },
		});
		true
	}
}

/// 形の基準にする範囲を返す。
fn base_shape(node: &Node, style: &Style, rect: Rect, area: ShapeBox) -> RoundedRect {
	match area {
		ShapeBox::Border => outer_shape(style, rect),
		ShapeBox::Padding => inner_shape(style, rect),
		ShapeBox::Content => content_shape(node, style, rect),
		ShapeBox::Margin => {
			let [top, right, bottom, left] = style
				.layout
				.margin
				.map(|side| -side.map_or(0.0, |length| length.resolve(0.0)));

			inset(
				outer_shape(style, rect),
				Insets {
					top,
					right,
					bottom,
					left,
				},
			)
		}
	}
}

/// 中心から、近い辺と遠い辺までの長さを返す。
fn reach(at: f32, length: f32) -> (f32, f32) {
	let (start, end) = (at.abs(), (length - at).abs());

	(start.min(end), start.max(end))
}

/// だ円を、角丸の四角形で表す。
fn ellipse(center: Point, across: f32, down: f32) -> RoundedRect {
	let (width, height) = (across.max(0.0), down.max(0.0));

	RoundedRect {
		rect: Rect::new(
			center.x - width,
			center.y - height,
			width * 2.0,
			height * 2.0,
		),
		radii: [Size { width, height }; 4],
	}
}

/// パスを平行移動する。
fn moved(path: &VectorPath, x: f32, y: f32) -> VectorPath {
	let at = |point: Point| Point {
		x: point.x + x,
		y: point.y + y,
	};

	VectorPath(
		path.0
			.iter()
			.map(|segment| match *segment {
				PathSegment::Move(to) => PathSegment::Move(at(to)),
				PathSegment::Line(to) => PathSegment::Line(at(to)),
				PathSegment::Quad(control, to) => PathSegment::Quad(at(control), at(to)),
				PathSegment::Cubic(first, second, to) => {
					PathSegment::Cubic(at(first), at(second), at(to))
				}
				PathSegment::Close => PathSegment::Close,
			})
			.collect(),
	)
}

/// 2つの点の間を返す。
fn between(a: Point, b: Point, t: f32) -> Point {
	Point {
		x: a.x + (b.x - a.x) * t,
		y: a.y + (b.y - a.y) * t,
	}
}

/// 1本の線を、曲線なら短い直線に分けて、始点と終点の組で渡す。`from` は線の始点。
///
/// `Move` と `Close` では何も渡さない。
pub(super) fn walk(from: Point, segment: &PathSegment, mut visit: impl FnMut(Point, Point)) {
	let mut curve = |at: &dyn Fn(f32) -> Point| {
		let mut last = from;

		for step in 1..=CURVE_STEPS {
			let next = at(f32::from(step) / f32::from(CURVE_STEPS));

			visit(last, next);
			last = next;
		}
	};

	match *segment {
		PathSegment::Line(to) => visit(from, to),
		PathSegment::Quad(control, to) => {
			curve(&|t: f32| between(between(from, control, t), between(control, to, t), t));
		}
		PathSegment::Cubic(first, second, to) => curve(&|t: f32| {
			let middle = between(first, second, t);

			between(
				between(between(from, first, t), middle, t),
				between(middle, between(second, to, t), t),
				t,
			)
		}),
		PathSegment::Move(_) | PathSegment::Close => {}
	}
}

/// 線の終点を返す。`Close` では `None`。
pub(super) fn end_of(segment: &PathSegment) -> Option<Point> {
	match *segment {
		PathSegment::Move(to)
		| PathSegment::Line(to)
		| PathSegment::Quad(_, to)
		| PathSegment::Cubic(_, _, to) => Some(to),
		PathSegment::Close => None,
	}
}

/// 点から右へ引いた線を、パスが何回横切るかを、向きの符号を付けて数える。
fn winding(path: &VectorPath, point: Point) -> i32 {
	let mut count = 0;
	let mut cross = |a: Point, b: Point| {
		if (a.y <= point.y) == (b.y <= point.y) {
			return;
		}

		let x = a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x);

		if x > point.x {
			count += if b.y > a.y { 1 } else { -1 };
		}
	};
	let (mut start, mut at) = (Point::default(), Point::default());

	for segment in &path.0 {
		match segment {
			// 閉じていない形も、始点と結んだ内側を数える。
			PathSegment::Move(to) => {
				cross(at, start);
				(start, at) = (*to, *to);
			}
			PathSegment::Close => {
				cross(at, start);
				at = start;
			}
			segment => {
				walk(at, segment, &mut cross);
				at = end_of(segment).unwrap_or(at);
			}
		}
	}

	cross(at, start);
	count
}
