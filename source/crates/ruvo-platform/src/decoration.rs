//! 文字の飾り線(CSSの `text-decoration`)の形を、描画命令にする。

use std::sync::Arc;

use crate::{Brush, Color, Command, LineCap, PathSegment, Point, Rect, Stroke, VectorPath};

/// 飾り線を引く場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinePlace {
	Under,
	Over,
	Through,
}

/// 飾り線の形。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineShape {
	#[default]
	Solid,
	Double,
	Dotted,
	Dashed,
	Wavy,
}

/// 文字に引く線の1本。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decoration {
	pub place: LinePlace,
	pub shape: LineShape,
	/// `None` は文字の色。
	pub color: Option<Color>,
	/// 太さ。`None` はフォントに任せる。
	pub thickness: Option<f32>,
	/// 下線を、基線から下へ離す長さ。`None` はフォントに任せる。
	pub offset: Option<f32>,
}

impl Decoration {
	/// 文字の色で引く、決まった形のない線を作る。
	pub fn new(place: LinePlace) -> Self {
		Self {
			place,
			shape: LineShape::Solid,
			color: None,
			thickness: None,
			offset: None,
		}
	}
}

/// 飾り線を引く、1行の中の文字の並び。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecoratedText {
	/// 左端と、基線の位置。
	pub start: Point,
	pub width: f32,
	/// 文字の色。
	pub color: Color,
	/// 基線から文字の上端までの長さ。
	pub ascent: f32,
	/// 基線から下線の上端までの長さと、下線の太さ。
	pub underline: (f32, f32),
	/// 基線から取り消し線の上端までの、上向きの長さと、取り消し線の太さ。
	pub strike: (f32, f32),
}

impl DecoratedText {
	/// 線を引く命令を加える。
	pub fn draw(&self, decoration: &Decoration, commands: &mut Vec<Command>) {
		let base = match decoration.place {
			LinePlace::Through => self.strike.1,
			LinePlace::Under | LinePlace::Over => self.underline.1,
		};
		let thickness = decoration.thickness.unwrap_or(base).max(1.0);
		let brush = Brush::Solid(decoration.color.unwrap_or(self.color));
		let top = match decoration.place {
			LinePlace::Under => self.start.y + decoration.offset.unwrap_or(self.underline.0),
			LinePlace::Over => self.start.y - self.ascent - thickness,
			// 太さを変えても、線の中央を動かさない。
			LinePlace::Through => self.start.y - self.strike.0 + (self.strike.1 - thickness) / 2.0,
		};
		let line = |top: f32| Command::Fill {
			shape: Rect::new(self.start.x, top, self.width, thickness).into(),
			brush: brush.clone(),
		};

		if self.width <= 0.0 {
			return;
		}

		match decoration.shape {
			LineShape::Solid => commands.push(line(top)),
			LineShape::Double => {
				// 2本目は、文字から遠い側に置く。取り消し線は、2本を元の位置の上下に分ける。
				let gap = thickness + 1.0;
				let (first, second) = match decoration.place {
					LinePlace::Under => (top, top + gap),
					LinePlace::Over => (top, top - gap),
					LinePlace::Through => (top - gap / 2.0, top + gap / 2.0),
				};

				commands.extend([line(first), line(second)]);
			}
			LineShape::Dotted => {
				let pattern = [0.0, thickness * 2.0];

				commands.push(self.straight(top, thickness, brush, LineCap::Round, &pattern));
			}
			LineShape::Dashed => {
				let pattern = match thickness >= 3.0 {
					true => [thickness * 2.0, thickness],
					false => [thickness * 3.0, thickness * 2.0],
				};

				commands.push(self.straight(top, thickness, brush, LineCap::Butt, &pattern));
			}
			LineShape::Wavy => commands.extend(self.wave(decoration.place, top, thickness, brush)),
		}
	}

	/// 点線か破線を引く。
	fn straight(
		&self,
		top: f32,
		thickness: f32,
		brush: Brush,
		cap: LineCap,
		pattern: &[f32],
	) -> Command {
		// 丸い点の半分は、線の始まりより前に出る。
		let inset = match cap {
			LineCap::Round => thickness / 2.0,
			_ => 0.0,
		};
		let y = top + thickness / 2.0;
		let from = Point {
			x: self.start.x + inset,
			y,
		};
		let to = Point {
			x: (self.start.x + self.width - inset).max(from.x),
			y,
		};
		let path = VectorPath(vec![PathSegment::Move(from), PathSegment::Line(to)]);

		Command::Stroke {
			path: Arc::new(path),
			stroke: Stroke {
				width: thickness,
				cap,
				dash: pattern.to_vec(),
				..Stroke::default()
			},
			brush,
		}
	}

	/// 波線を引く。左右の端は、文字の幅で切る。
	fn wave(&self, place: LinePlace, top: f32, thickness: f32, brush: Brush) -> [Command; 3] {
		let step = (thickness * 2.0).round() + 0.5;
		let height = (thickness * 3.0).round() + 0.5;
		// 波が文字に重ならないように、外側へずらす。
		let y = match place {
			LinePlace::Under => top + thickness / 2.0 + height * 0.3,
			LinePlace::Over => top + thickness / 2.0 - height * 0.3,
			LinePlace::Through => top + thickness / 2.0,
		};
		let right = self.start.x + self.width;
		let mut x = self.start.x;
		let mut path = vec![PathSegment::Move(Point { x, y })];

		while x < right {
			let middle = x + step;

			path.push(PathSegment::Cubic(
				Point {
					x: middle,
					y: y + height,
				},
				Point {
					x: middle,
					y: y - height,
				},
				Point {
					x: x + step * 2.0,
					y,
				},
			));
			x += step * 2.0;
		}

		let area = Rect::new(
			self.start.x,
			y - height - thickness,
			self.width,
			(height + thickness) * 2.0,
		);

		[
			Command::PushClip(area.into()),
			Command::Stroke {
				path: Arc::new(VectorPath(path)),
				stroke: Stroke {
					width: thickness,
					..Stroke::default()
				},
				brush,
			},
			Command::PopClip,
		]
	}
}
