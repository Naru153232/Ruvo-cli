//! 枠線の描画。
//!
//! 主な機能
//! - 四辺が同じ色の枠線は、1つの輪で描く
//! - 色の違う辺は、角の境目で輪を分けて描く。同じ色で隣り合う辺は、筋が出ないようにまとめる
//! - 破線と点線は、枠線の中央に沿って引く。端がそろうように、間隔を長さに合わせて変える

use std::sync::Arc;

use ruvo_platform::{
	Brush, Color, Command, FillRule, Insets, LineCap, PathSegment, Point, Rect, RoundedRect,
	Stroke, VectorPath,
};

use super::Painter;
use super::boxes::inset;
use super::clip_path::{end_of, walk};
use crate::css::style::{LineKind, Style};

/// 辺の描き方。線の種類と、線の外側の半分と内側の半分の色。
type Look = (LineKind, Color, Color);
/// 途切れない線を分けた輪の1つ。外側の形、内側の形、色。
type Band = (RoundedRect, RoundedRect, Color);

/// 1つの線に並べる点の数の上限。超えるほど長い線は、実線で描く。
const MAX_DASHES: f32 = 10_000.0;
/// 上から時計回りの、辺をたどる向き。
const ALONG: [(f32, f32); 4] = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];

/// 角ごとの、角から弧の中心へ向かう横と縦の向き。左上から時計回り。
const INWARD: [(f32, f32); 4] = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];

/// 枠線の角の1つ。弧は時計回りにたどり、`split` で前の辺と次の辺に分ける。
struct Corner {
	center: Point,
	/// 弧の横と縦の半径。丸くない角では0。
	radii: (f32, f32),
	/// 弧を始める角度と、2つの辺を分ける角度。
	start: f32,
	split: f32,
}

impl Corner {
	/// 角 `index` を、`toward` の向きに引いた線で分ける。`toward` は辺の太さで、負にならない。
	fn new(shape: &RoundedRect, index: usize, toward: (f32, f32)) -> Self {
		let at = corners(shape.rect)[index];
		let radius = shape.radii[index];
		let radii = match radius.width > 0.0 && radius.height > 0.0 {
			true => (radius.width, radius.height),
			false => (0.0, 0.0),
		};
		let (across, down) = INWARD[index];
		let quarter = std::f32::consts::FRAC_PI_2;
		// 角を原点、半径を1とした座標で、線と弧の交わる角度を求める。0は縦の辺の側の端。
		let angle = match radii.0 > 0.0 {
			true => crossing(toward.0 / radii.0, toward.1 / radii.1),
			false => 0.0,
		};
		// 左上と右下では縦の辺から、右上と左下では横の辺から始まる。
		let turn = match index % 2 {
			0 => angle,
			_ => quarter - angle,
		};
		let start = quarter * (index as f32 + 2.0);

		Self {
			center: Point {
				x: at.x + across * radii.0,
				y: at.y + down * radii.1,
			},
			radii,
			start,
			split: start + turn,
		}
	}

	/// 角度の位置にある、弧の上の点を返す。
	fn at(&self, angle: f32) -> Point {
		Point {
			x: self.center.x + angle.cos() * self.radii.0,
			y: self.center.y + angle.sin() * self.radii.1,
		}
	}

	/// 弧の終わりの角度を返す。
	fn end(&self) -> f32 {
		self.start + std::f32::consts::FRAC_PI_2
	}

	/// 弧の始点までの直線と、`from` から `to` までの弧を加える。弧は4分の1周以下にする。
	fn trace(&self, path: &mut Vec<PathSegment>, from: f32, to: f32) {
		let first = self.at(from);

		path.push(match path.is_empty() {
			true => PathSegment::Move(first),
			false => PathSegment::Line(first),
		});

		if self.radii.0 <= 0.0 || from == to {
			return;
		}

		// 弧を3次の曲線で近似するときの、制御点までの長さ。
		let reach = 4.0 / 3.0 * ((to - from) / 4.0).tan();
		let control = |angle: f32, reach: f32| {
			let at = self.at(angle);

			Point {
				x: at.x - angle.sin() * self.radii.0 * reach,
				y: at.y + angle.cos() * self.radii.1 * reach,
			}
		};

		path.push(PathSegment::Cubic(
			control(from, reach),
			control(to, -reach),
			self.at(to),
		));
	}
}

/// 原点から `(x, y)` の向きの線が、中心 `(1, 1)` で半径1の円と最初に交わる位置を返す。
///
/// 値は、縦の辺に接する点 `(0, 1)` から測った角度。
fn crossing(x: f32, y: f32) -> f32 {
	let length = x.hypot(y);

	if length <= 0.0 {
		return std::f32::consts::FRAC_PI_4;
	}

	let (x, y) = (x / length, y / length);
	let distance = x + y - (2.0 * x * y).max(0.0).sqrt();

	(1.0 - distance * y).atan2(1.0 - distance * x)
}

/// 四角形の角を、左上から時計回りに返す。
fn corners(rect: Rect) -> [Point; 4] {
	let point = |x, y| Point { x, y };

	[
		point(rect.x, rect.y),
		point(rect.right(), rect.y),
		point(rect.right(), rect.bottom()),
		point(rect.x, rect.bottom()),
	]
}

/// 描き方が同じで隣り合う辺を、最初の辺の番号と辺の数にまとめる。太さのない辺と透明な辺は除く。
/// 途切れる線は、辺ごとに間隔を決めるのでまとめない。
fn runs(widths: [f32; 4], looks: &[Look; 4]) -> Vec<(usize, usize)> {
	let shown = |side: usize| {
		let (_, first, second) = looks[side];

		widths[side] > 0.0 && !(first.is_transparent() && second.is_transparent())
	};
	let joins = |side: usize| {
		let before = (side + 3) % 4;

		shown(side) && shown(before) && looks[side] == looks[before] && !looks[side].0.is_broken()
	};

	(0..4)
		.filter(|side| shown(*side) && !joins(*side))
		.map(|side| {
			let more = (1..4).take_while(|step| joins((side + step) % 4)).count();

			(side, more + 1)
		})
		.collect()
}

impl Painter<'_> {
	/// 枠線を描く。
	pub(super) fn border(&mut self, style: &Style, outer: RoundedRect) {
		let widths = style.layout.border;

		if widths.iter().all(|width| *width <= 0.0) {
			return;
		}

		let colors = style.paint.border_color.map(|c| c.unwrap_or(style.color()));

		self.lines(
			outer,
			widths,
			colors,
			style.layout.border_line.map(|line| line.kind),
		);
	}

	/// 四辺の線を、上から時計回りに並べた太さ、色、種類で描く。
	pub(super) fn lines(
		&mut self,
		outer: RoundedRect,
		widths: [f32; 4],
		colors: [Color; 4],
		kinds: [LineKind; 4],
	) {
		let pixel = 1.0 / self.viewport.scale;
		let looks: [Look; 4] =
			std::array::from_fn(|side| look(kinds[side], side, widths[side], colors[side], pixel));
		let mut used = (0..4)
			.filter(|side| widths[*side] > 0.0)
			.map(|side| looks[side]);
		let Some(first) = used.next() else {
			return;
		};
		let is_same = used.all(|look| look == first);

		if is_same && !first.0.is_broken() {
			for (outer, inner, color) in self.bands(outer, widths, first).into_iter().flatten() {
				self.ring(outer, inner, color);
			}

			return;
		}

		let is_even = is_same && widths.iter().all(|width| *width == widths[0]);

		if is_even && !outer.is_sharp() {
			self.broken_ring(outer, widths[0], first);
			return;
		}

		for (side, count) in runs(widths, &looks) {
			if looks[side].0.is_broken() {
				self.broken_side(outer, widths, side, looks[side], is_even);
				continue;
			}

			for band in self.bands(outer, widths, looks[side]).into_iter().flatten() {
				self.solid_sides(band, widths, side, count);
			}
		}
	}

	/// 途切れない線を、色ごとの輪に分ける。
	fn bands(&self, outer: RoundedRect, widths: [f32; 4], look: Look) -> [Option<Band>; 2] {
		let (kind, first, second) = look;
		let pixel = 1.0 / self.viewport.scale;
		// 輪の1つの太さが、物理ピクセルの倍数になるようにする。
		let share = |by: f32| widths.map(|width| self.snap_value(width * by).max(pixel).min(width));
		let inner = inset(outer, insets(widths));

		match kind {
			LineKind::Double => {
				let line = share(1.0 / 3.0);
				let rest = std::array::from_fn(|side| widths[side] - line[side]);

				[
					Some((outer, inset(outer, insets(line)), first)),
					Some((inset(outer, insets(rest)), inner, second)),
				]
			}
			LineKind::Groove => {
				let middle = inset(outer, insets(share(0.5)));

				[Some((outer, middle, first)), Some((middle, inner, second))]
			}
			_ => [Some((outer, inner, first)), None],
		}
	}

	/// 輪のうち、`side` から時計回りに `count` 個の辺を塗る。
	fn solid_sides(
		&mut self,
		(outer, inner, color): Band,
		widths: [f32; 4],
		side: usize,
		count: usize,
	) {
		if color.is_transparent() {
			return;
		}

		let (o, i) = (corners(outer.rect), corners(inner.rect));
		let next = (side + 1) % 4;

		// 角のない1辺は、曲線を使わずに描ける。
		self.commands.push(match outer.is_sharp() && count == 1 {
			true => Command::Quad {
				points: [o[side], o[next], i[next], i[side]],
				color,
			},
			false => Command::Path {
				path: Arc::new(part(&outer.fitted(), &inner.fitted(), widths, side, count)),
				rule: FillRule::NonZero,
				brush: Brush::Solid(color),
			},
		});
	}

	/// 四辺が同じ角丸の枠線を、途切れる線で1周する。
	fn broken_ring(&mut self, outer: RoundedRect, width: f32, (kind, color, _): Look) {
		let middle = inset(outer, insets([width / 2.0; 4])).fitted();
		let mut path = Vec::new();

		for index in 0..4 {
			let corner = Corner::new(&middle, index, (1.0, 1.0));

			corner.trace(&mut path, corner.start, corner.end());
		}

		path.push(PathSegment::Close);
		self.broken_line(path, kind, width, color, true);
	}

	/// 1つの辺を、途切れる線で引く。`is_even` は、四辺の太さと描き方が同じか。
	fn broken_side(
		&mut self,
		outer: RoundedRect,
		widths: [f32; 4],
		side: usize,
		(kind, color, _): Look,
		is_even: bool,
	) {
		let [top, right, bottom, left] = widths;
		let toward = [(left, top), (right, top), (right, bottom), (left, bottom)];
		let (before, next) = ((side + 3) % 4, (side + 1) % 4);
		let width = widths[side];
		let middle = inset(outer, insets(widths.map(|width| width / 2.0))).fitted();
		let first = Corner::new(&middle, side, toward[side]);
		let last = Corner::new(&middle, next, toward[next]);
		let mut path = Vec::new();

		first.trace(&mut path, first.split, first.end());
		last.trace(&mut path, last.start, last.split);

		// 丸くない角では、破線は枠の端から始め、点は枠の内側に収める。
		let margin = match kind {
			LineKind::Dotted => width / 2.0,
			_ => 0.0,
		};
		let (across, down) = ALONG[side];
		let shifted = |at: Point, by: f32| Point {
			x: at.x + across * by,
			y: at.y + down * by,
		};

		if first.radii.0 <= 0.0
			&& let Some(PathSegment::Move(at)) = path.first_mut()
		{
			*at = shifted(*at, margin - widths[before] / 2.0);
		}

		if last.radii.0 <= 0.0
			&& let Some(PathSegment::Line(at)) = path.last_mut()
		{
			*at = shifted(*at, widths[next] / 2.0 - margin);
		}

		// 隣の辺の線と重なる角は、境目で切り分ける。同じ不透明な色なら、重なっても見えない。
		let is_shared = widths[before] > 0.0 || widths[next] > 0.0;
		let is_clipped = !outer.is_sharp() || (is_shared && !(is_even && color.a >= 1.0));

		if is_clipped {
			let inner = inset(outer, insets(widths)).fitted();

			self.commands.push(Command::PushClipPath {
				path: Arc::new(part(&outer, &inner, widths, side, 1)),
				rule: FillRule::NonZero,
			});
		}

		self.broken_line(path, kind, width, color, false);

		if is_clipped {
			self.commands.push(Command::PopClip);
		}
	}

	/// 線に沿って破線か点線を引く。
	fn broken_line(
		&mut self,
		path: Vec<PathSegment>,
		kind: LineKind,
		width: f32,
		color: Color,
		is_closed: bool,
	) {
		let length = length(&path);

		if length <= 0.0 || color.is_transparent() {
			return;
		}

		// 1画素の点は丸く見えず薄くなるので、四角にする。
		let is_round = kind == LineKind::Dotted && width * self.viewport.scale >= 2.0;
		let dash = match kind {
			LineKind::Dotted if is_round => dots(width, length, is_closed),
			LineKind::Dotted => dashes(width, width, length, is_closed),
			_ if width >= 3.0 => dashes(width * 2.0, width, length, is_closed),
			_ => dashes(width * 3.0, width * 2.0, length, is_closed),
		};
		let cap = match is_round && !dash.is_empty() {
			true => LineCap::Round,
			false => LineCap::Butt,
		};

		self.commands.push(Command::Stroke {
			path: Arc::new(VectorPath(path)),
			stroke: Stroke {
				width,
				cap,
				dash,
				..Stroke::default()
			},
			brush: Brush::Solid(color),
		});
	}
}

/// 辺の描き方を決める。細くて分けられない線は、実線にする。
fn look(kind: LineKind, side: usize, width: f32, color: Color, pixel: f32) -> Look {
	// 光は左上から当たる。くぼんだ枠では、上と左の辺が暗くなる。
	let is_lit = matches!(side, 1 | 2);
	let (dark, light) = shades(color);
	let (sunken, raised) = match is_lit {
		true => (light, dark),
		false => (dark, light),
	};

	match kind {
		LineKind::Double if width < pixel * 3.0 => (LineKind::Solid, color, color),
		LineKind::Groove | LineKind::Ridge if width < pixel * 2.0 => {
			(LineKind::Solid, color, color)
		}
		LineKind::Groove => (LineKind::Groove, sunken, raised),
		LineKind::Ridge => (LineKind::Groove, raised, sunken),
		LineKind::Inset => (LineKind::Solid, sunken, sunken),
		LineKind::Outset => (LineKind::Solid, raised, raised),
		kind => (kind, color, color),
	}
}

/// 立体に見せる線の、暗い色と明るい色を返す。黒に近い色は、明るい方を変える。
fn shades(color: Color) -> (Color, Color) {
	let with = |change: fn(f32) -> f32| Color {
		r: change(color.r),
		g: change(color.g),
		b: change(color.b),
		a: color.a,
	};

	match color.r.max(color.g).max(color.b) < 0.2 {
		true => (color, with(|value| value + 0.3)),
		false => (with(|value| value * 0.6), color),
	}
}

/// 上から時計回りに並べた太さを、四辺の幅にする。
fn insets([top, right, bottom, left]: [f32; 4]) -> Insets {
	Insets {
		top,
		right,
		bottom,
		left,
	}
}

/// 線の長さを、曲線を短い直線に分けて求める。
fn length(path: &[PathSegment]) -> f32 {
	let mut total = 0.0;
	let (mut start, mut at) = (Point::default(), Point::default());
	let mut add = |a: Point, b: Point| total += (b.x - a.x).hypot(b.y - a.y);

	for segment in path {
		match segment {
			PathSegment::Move(to) => start = *to,
			PathSegment::Close => add(at, start),
			segment => walk(at, segment, &mut add),
		}

		at = end_of(segment).unwrap_or(start);
	}

	total
}

/// 丸い点の間隔を、両端に点が来るように決める。長さ0の線の丸い端が点になる。
fn dots(width: f32, length: f32, is_closed: bool) -> Vec<f32> {
	let count = (length / (width * 2.0)).round();

	if count > MAX_DASHES {
		return Vec::new();
	}

	// 計算の誤差で、開いた線の最後の点が消えたり、1周した線の点が重なったりしないようにする。
	let step = match is_closed {
		true => length / count.max(1.0) * 1.0001,
		false if count < 1.0 => length + width,
		false => length / count * 0.9999,
	};

	vec![0.0, step]
}

/// 破線の長さと間隔を、開いた線では両端が線になり、1周した線では継ぎ目がないように決める。
/// 分けられないほど短い線では、空にして実線にする。
fn dashes(dash: f32, gap: f32, length: f32, is_closed: bool) -> Vec<f32> {
	let period = dash + gap;
	let count = match is_closed {
		true => (length / period).round(),
		false => ((length + gap) / period).round(),
	};

	if !(2.0..=MAX_DASHES).contains(&count) {
		return Vec::new();
	}

	if is_closed {
		let scale = length / (count * period);

		return vec![dash * scale, gap * scale];
	}

	let gap = (length - dash * count) / (count - 1.0);

	match gap > 0.0 {
		true => vec![dash, gap],
		false => Vec::new(),
	}
}

/// 輪のうち、`side` から時計回りに `count` 個の辺を囲む線を返す。
fn part(
	outer: &RoundedRect,
	inner: &RoundedRect,
	[top, right, bottom, left]: [f32; 4],
	side: usize,
	count: usize,
) -> VectorPath {
	// 境目は、外側の角と内側の角を結ぶ線にする。
	let toward = [(left, top), (right, top), (right, bottom), (left, bottom)];
	let corner = |shape: &RoundedRect, step: usize| {
		let index = (side + step) % 4;

		Corner::new(shape, index, toward[index])
	};
	let mut path = Vec::new();

	for step in 0..=count {
		let corner = corner(outer, step);
		let from = if step == 0 {
			corner.split
		} else {
			corner.start
		};
		let to = if step == count {
			corner.split
		} else {
			corner.end()
		};

		corner.trace(&mut path, from, to);
	}

	// 内側は逆向きにたどって戻る。
	for step in (0..=count).rev() {
		let corner = corner(inner, step);
		let from = if step == count {
			corner.split
		} else {
			corner.end()
		};
		let to = if step == 0 {
			corner.split
		} else {
			corner.start
		};

		corner.trace(&mut path, from, to);
	}

	path.push(PathSegment::Close);
	VectorPath(path)
}
