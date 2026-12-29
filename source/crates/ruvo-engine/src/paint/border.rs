//! 枠線の描画。
//!
//! 主な機能
//! - 四辺が同じ色の枠線は、1つの輪で描く
//! - 色の違う辺は、角の境目で輪を分けて描く。同じ色で隣り合う辺は、筋が出ないようにまとめる

use std::sync::Arc;

use ruvo_platform::{
	Brush, Color, Command, FillRule, PathSegment, Point, Rect, RoundedRect, VectorPath,
};

use super::Painter;
use super::boxes::inset;
use crate::css::style::Style;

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

/// 色が同じで隣り合う辺を、最初の辺の番号と辺の数にまとめる。太さのない辺と透明な辺は除く。
fn runs(widths: [f32; 4], colors: [Color; 4]) -> Vec<(usize, usize)> {
	let shown = |side: usize| widths[side] > 0.0 && !colors[side].is_transparent();
	let joins = |side: usize| {
		let before = (side + 3) % 4;

		shown(side) && shown(before) && colors[side] == colors[before]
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
		let inner = inset(outer, style.layout.border_insets());
		let mut used = (0..4)
			.filter(|side| widths[*side] > 0.0)
			.map(|side| colors[side]);
		let first = used.next().unwrap_or_default();

		if used.all(|color| color == first) {
			return self.ring(outer, inner, first);
		}

		let (o, i) = (corners(outer.rect), corners(inner.rect));
		let is_sharp = outer.is_sharp();

		for (side, count) in runs(widths, colors) {
			let next = (side + 1) % 4;

			// 角のない1辺は、曲線を使わずに描ける。
			self.commands.push(match is_sharp && count == 1 {
				true => Command::Quad {
					points: [o[side], o[next], i[next], i[side]],
					color: colors[side],
				},
				false => Command::Path {
					path: Arc::new(part(&outer, &inner.fitted(), widths, side, count)),
					rule: FillRule::NonZero,
					brush: Brush::Solid(colors[side]),
				},
			});
		}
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
