//! 境界の型を、vello_cpuの図形と色に直す。

use std::f64::consts::{FRAC_PI_2, PI};

use ruvo_platform as api;
use vello_cpu::PaintType;
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{Affine, Arc, BezPath, Cap, Join, PathEl, Point, Rect, Shape, Stroke};
use vello_cpu::peniko::{ColorStop, Gradient};

/// 曲線を直線の集まりにするときの誤差。
const TOLERANCE: f64 = 0.05;

/// 四角形を変換する。
pub fn rect(rect: api::Rect) -> Rect {
	let (x, y) = (f64::from(rect.x), f64::from(rect.y));

	Rect::new(x, y, x + f64::from(rect.width), y + f64::from(rect.height))
}

/// 色を変換する。
pub fn color(color: api::Color) -> AlphaColor<Srgb> {
	AlphaColor::new([color.r, color.g, color.b, color.a])
}

/// 変形を変換する。
pub fn affine(transform: &api::Transform) -> Affine {
	Affine::new(transform.0.map(f64::from))
}

/// 角丸の四角形をパスにする。
///
/// kurbo の `RoundedRect` は半径を短い辺の半分で切り、縦横で違う半径も持てないので、自分で作る。
pub fn path(shape: &api::RoundedRect) -> BezPath {
	let area = rect(shape.rect);

	if shape.is_sharp() {
		return area.to_path(TOLERANCE);
	}

	// 角の位置、弧の中心がある向き、弧を始める角度。左上から時計回り。
	let corners = [
		((area.x0, area.y0), (1.0, 1.0), PI),
		((area.x1, area.y0), (-1.0, 1.0), PI + FRAC_PI_2),
		((area.x1, area.y1), (-1.0, -1.0), 0.0),
		((area.x0, area.y1), (1.0, -1.0), FRAC_PI_2),
	];
	let mut outline = BezPath::new();
	let radii = shape.fitted().radii;

	for (((x, y), toward, start), radius) in corners.into_iter().zip(radii) {
		let (across, down) = (f64::from(radius.width), f64::from(radius.height));

		if across <= 0.0 || down <= 0.0 {
			extend(&mut outline, Point::new(x, y));
			continue;
		}

		let center = Point::new(x + toward.0 * across, y + toward.1 * down);
		let arc = Arc::new(center, (across, down), start, FRAC_PI_2, 0.0);

		extend(
			&mut outline,
			center + (start.cos() * across, start.sin() * down),
		);
		outline.extend(arc.append_iter(TOLERANCE));
	}

	outline.close_path();
	outline
}

/// パスの続きに直線を加える。何もなければ、その点から始める。
fn extend(path: &mut BezPath, to: Point) {
	// `is_empty` は、始点だけのパスも空とみなす。
	match path.elements().is_empty() {
		true => path.move_to(to),
		false => path.line_to(to),
	}
}

/// 切り抜きに使うパス。`size` は描く面の幅と高さ。
///
/// vello_common 0.5.0 は、描く面の右端をまたぐ角丸の切り抜きで、中を塗ると異常終了する
/// ことがある。横にはみ出した角丸の画像やカードで起きるので、はみ出すときは、こちらで
/// 面の内側だけの多角形にする。回転した切り抜きはそのまま渡す。
pub fn clip_path(shape: &api::RoundedRect, transform: Affine, size: (u16, u16)) -> BezPath {
	let outline = path(shape);
	let [a, b, c, d, e, _] = transform.as_coeffs();
	let right = a * f64::from(shape.rect.x + shape.rect.width) + e;

	if shape.is_sharp() || b != 0.0 || c != 0.0 || a <= 0.0 || d <= 0.0 {
		return outline;
	}

	if right < f64::from(size.0) {
		return outline;
	}

	let mut points = Vec::new();

	vello_cpu::kurbo::flatten(&outline, TOLERANCE / a.max(d), |element| match element {
		PathEl::MoveTo(p) | PathEl::LineTo(p) => points.push(transform * p),
		_ => {}
	});

	let limit = f64::from(size.0);
	let mut kept: Vec<Point> = Vec::new();

	// 右端より左の部分を残す (Sutherland-Hodgman)。
	for (index, &next) in points.iter().enumerate() {
		let last = points[(index + points.len() - 1) % points.len()];

		if (last.x <= limit) != (next.x <= limit) {
			let t = (limit - last.x) / (next.x - last.x);

			kept.push(Point::new(limit, last.y + (next.y - last.y) * t));
		}

		if next.x <= limit {
			kept.push(next);
		}
	}

	let mut result = BezPath::new();

	for (index, &p) in kept.iter().enumerate() {
		match index {
			0 => result.move_to(transform.inverse() * p),
			_ => result.line_to(transform.inverse() * p),
		}
	}

	if !kept.is_empty() {
		result.close_path();
	}

	result
}

/// 切り抜きに使う、直線と曲線の形。[`clip_path`] と同じ理由で、描く面の右端より外を取り除く。
pub fn clip_outline(shape: &api::VectorPath, transform: Affine, size: (u16, u16)) -> BezPath {
	let outline = vector_path(shape);
	let limit = f64::from(size.0);
	let right = vector_extent(shape).map_or(0.0, |extent| transform.transform_rect_bbox(extent).x1);

	// 逆にたどれない変形では、どの部分も見えない。
	if right < limit || transform.determinant() == 0.0 {
		return outline;
	}

	let back = transform.inverse();
	let mut result = BezPath::new();
	let mut points: Vec<Point> = Vec::new();

	vello_cpu::kurbo::flatten(transform * outline, TOLERANCE, |element| match element {
		PathEl::MoveTo(p) => {
			add_left_part(&mut result, &points, limit, back);
			points.clear();
			points.push(p);
		}
		PathEl::LineTo(p) => points.push(p),
		_ => {}
	});
	add_left_part(&mut result, &points, limit, back);
	result
}

/// 1つの閉じた多角形のうち、`limit` より左の部分を加える (Sutherland-Hodgman)。
fn add_left_part(result: &mut BezPath, points: &[Point], limit: f64, back: Affine) {
	let mut kept: Vec<Point> = Vec::new();

	for (index, &next) in points.iter().enumerate() {
		let last = points[(index + points.len() - 1) % points.len()];

		if (last.x <= limit) != (next.x <= limit) {
			let t = (limit - last.x) / (next.x - last.x);

			kept.push(Point::new(limit, last.y + (next.y - last.y) * t));
		}

		if next.x <= limit {
			kept.push(next);
		}
	}

	let Some((first, rest)) = kept.split_first() else {
		return;
	};

	result.move_to(back * *first);

	for p in rest {
		result.line_to(back * *p);
	}

	result.close_path();
}

/// 四角形の4点をパスにする。
pub fn quad_path(points: &[api::Point; 4]) -> BezPath {
	let mut path = BezPath::new();

	path.move_to(point(points[0]));

	for next in &points[1..] {
		path.line_to(point(*next));
	}

	path.close_path();
	path
}

/// 直線と曲線をつないだ形を変換する。
pub fn vector_path(path: &api::VectorPath) -> BezPath {
	let mut result = BezPath::new();

	for segment in &path.0 {
		match *segment {
			api::PathSegment::Move(to) => result.move_to(point(to)),
			api::PathSegment::Line(to) => result.line_to(point(to)),
			api::PathSegment::Quad(control, to) => result.quad_to(point(control), point(to)),
			api::PathSegment::Cubic(first, second, to) => {
				result.curve_to(point(first), point(second), point(to));
			}
			api::PathSegment::Close => result.close_path(),
		}
	}

	result
}

/// 始点、終点、制御点がすべて収まる範囲を返す。曲線はこの外へ出ない。
pub fn vector_extent(path: &api::VectorPath) -> Option<Rect> {
	vector_path(path)
		.elements()
		.iter()
		.filter_map(|element| {
			let end = element.end_point()?;
			let whole = Rect::from_points(end, end);

			Some(match *element {
				PathEl::QuadTo(control, _) => whole.union_pt(control),
				PathEl::CurveTo(first, second, _) => whole.union_pt(first).union_pt(second),
				_ => whole,
			})
		})
		.reduce(|all, part| all.union(part))
}

/// 線の引き方を変換する。
pub fn stroke(stroke: &api::Stroke) -> Stroke {
	let cap = match stroke.cap {
		api::LineCap::Butt => Cap::Butt,
		api::LineCap::Round => Cap::Round,
		api::LineCap::Square => Cap::Square,
	};
	let join = match stroke.join {
		api::LineJoin::Miter => Join::Miter,
		api::LineJoin::Round => Join::Round,
		api::LineJoin::Bevel => Join::Bevel,
	};
	let dash = stroke.dash.iter().map(|length| f64::from(*length));

	Stroke::new(stroke.width.into())
		.with_caps(cap)
		.with_join(join)
		.with_miter_limit(stroke.miter_limit.into())
		.with_dashes(stroke.dash_offset.into(), dash)
}

/// 線がパスから外側へ広がる長さの上限を返す。
pub fn stroke_reach(stroke: &api::Stroke) -> f64 {
	let corner = match stroke.join {
		api::LineJoin::Miter => f64::from(stroke.miter_limit).max(1.0),
		api::LineJoin::Round | api::LineJoin::Bevel => 1.0,
	};
	let end = match stroke.cap {
		api::LineCap::Square => std::f64::consts::SQRT_2,
		api::LineCap::Butt | api::LineCap::Round => 1.0,
	};

	f64::from(stroke.width) / 2.0 * corner.max(end)
}

/// 点を変換する。
fn point(point: api::Point) -> Point {
	Point::new(point.x.into(), point.y.into())
}

/// 影が四角形の外側へ広がる長さを返す。標準偏差の3倍より外側は、ほとんど見えない。
pub fn shadow_reach(deviation: f32) -> f64 {
	f64::from(deviation) * 3.0 + 1.0
}

/// 影が見える範囲から、影を描かない部分を抜いたパスを返す。偶奇の規則で塗る。
pub fn shadow_path(
	shape: &api::RoundedRect,
	deviation: f32,
	cutout: Option<&api::RoundedRect>,
) -> BezPath {
	let reach = shadow_reach(deviation);
	let mut area = rect(shape.rect).inflate(reach, reach).to_path(TOLERANCE);

	if let Some(cutout) = cutout {
		area.extend(path(cutout));
	}

	area
}

/// 塗り方と、塗り方だけに掛ける変形に変換する。
pub fn brush_paint(brush: &api::Brush) -> (PaintType, Affine) {
	match brush {
		api::Brush::Solid(solid) => (color(*solid).into(), Affine::IDENTITY),
		api::Brush::Linear { from, to, stops } => {
			let gradient = Gradient::new_linear(point(*from), point(*to));

			(with_stops(gradient, stops), Affine::IDENTITY)
		}
		api::Brush::Radial {
			center,
			radii,
			stops,
		} => {
			// 半径1の円を、楕円の位置と大きさに合わせる。
			let fit = Affine::translate(point(*center).to_vec2())
				* Affine::scale_non_uniform(radii.width.into(), radii.height.into());

			(
				with_stops(Gradient::new_radial(Point::ZERO, 1.0), stops),
				fit,
			)
		}
		api::Brush::Conic {
			center,
			angle,
			stops,
		} => {
			// vello_cpu は右向きを0とし、1周の外の角度を扱わないので、塗り方の方を回す。
			let turn = Affine::translate(point(*center).to_vec2())
				* Affine::rotate(f64::from(*angle) - FRAC_PI_2);
			let gradient = Gradient::new_sweep(Point::ZERO, 0.0, std::f32::consts::TAU);

			(with_stops(gradient, stops), turn)
		}
	}
}

/// グラデーションに色を加える。
fn with_stops(gradient: Gradient, stops: &[(f32, api::Color)]) -> PaintType {
	let stops: Vec<ColorStop> = stops
		.iter()
		.map(|(offset, stop)| ColorStop::from((*offset, color(*stop))))
		.collect();

	gradient.with_stops(&*stops).into()
}

/// 画像の画素を、`target` いっぱいに広げる変形を返す。
pub fn fit_image(target: api::Rect, width: u16, height: u16) -> Affine {
	let scale = |length: f32, pixels: u16| f64::from(length) / f64::from(pixels.max(1));

	Affine::translate((f64::from(target.x), f64::from(target.y)))
		* Affine::scale_non_uniform(scale(target.width, width), scale(target.height, height))
}
