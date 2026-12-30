//! `canvas` 要素の `commands` 属性を検証し、描く図形の並びにする。
//!
//! 座標と長さは論理ピクセルで、要素の余白の内側の左上を原点とする。
//! 読めない命令は飛ばして説明を返し、残りは描く。

mod look;

use std::sync::Arc;

use ruvo_platform::{
	FillRule, LineJoin, PathSegment, Point, Rect, RoundedRect, Stroke, VectorPath,
};
use serde::Deserialize;
use serde_json::Value;

use crate::vector;
use look::{Look, RawLook, ink};

pub use look::{Ink, Paint};

/// 1つの要素で描ける命令の数。
const MAX_COMMANDS: usize = 20_000;
/// 座標と長さの絶対値の上限。計算の途中で無限大になる値を、描画側へ渡さない。
const MAX_LENGTH: f32 = 1_000_000.0;

/// 検証の済んだ1つの命令。
pub struct Item {
	pub opacity: f32,
	pub shape: Shape,
}

/// 描く図形。
pub enum Shape {
	/// 四角形、角丸の四角形、円。線は辺の中央に引く、1色の実線だけ。
	Box {
		shape: RoundedRect,
		fill: Option<Paint>,
		stroke: Option<(Ink, f32)>,
	},
	/// 直線と曲線をつないだ形。
	Path {
		path: Arc<VectorPath>,
		rule: FillRule,
		fill: Option<Paint>,
		stroke: Option<(Paint, Stroke)>,
	},
	/// `at` は、1行目の上端の、`align` で決まる位置。
	Text {
		at: Point,
		text: String,
		ink: Ink,
		size: Option<f32>,
		weight: Option<u16>,
		align: Align,
	},
	Image {
		source: String,
		shape: RoundedRect,
	},
}

/// 指定した位置に合わせる、文字の側。
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
	#[default]
	Start,
	Center,
	End,
}

/// 形が重なる部分の塗り方。
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Rule {
	#[default]
	NonZero,
	EvenOdd,
}

/// SDKから届いた形のままの命令。
#[derive(Deserialize)]
#[serde(
	tag = "type",
	rename_all = "lowercase",
	rename_all_fields = "camelCase"
)]
enum Raw {
	Rect {
		x: f32,
		y: f32,
		width: f32,
		height: f32,
		#[serde(default)]
		radius: f32,
		#[serde(flatten)]
		look: RawLook,
	},
	Circle {
		x: f32,
		y: f32,
		radius: f32,
		#[serde(flatten)]
		look: RawLook,
	},
	Line {
		x1: f32,
		y1: f32,
		x2: f32,
		y2: f32,
		#[serde(flatten)]
		look: RawLook,
	},
	Polygon {
		points: Vec<[f32; 2]>,
		closed: Option<bool>,
		#[serde(default)]
		fill_rule: Rule,
		#[serde(flatten)]
		look: RawLook,
	},
	Path {
		d: String,
		#[serde(default)]
		fill_rule: Rule,
		#[serde(flatten)]
		look: RawLook,
	},
	Text {
		x: f32,
		y: f32,
		text: String,
		fill: Option<String>,
		size: Option<f32>,
		weight: Option<u16>,
		#[serde(default)]
		align: Align,
	},
	Image {
		x: f32,
		y: f32,
		width: f32,
		height: f32,
		src: String,
		#[serde(default)]
		radius: f32,
	},
}

/// `commands` 属性を読む。問題があれば、最初の1件の説明も返す。
pub fn read(json: &str) -> (Vec<Item>, Option<String>) {
	let values: Vec<Value> = match serde_json::from_str(json) {
		Ok(values) => values,
		Err(error) => {
			return (
				Vec::new(),
				Some(format!("Cannot read the Canvas commands: {error}")),
			);
		}
	};
	let mut problem = (values.len() > MAX_COMMANDS)
		.then(|| format!("Canvas accepts up to {MAX_COMMANDS} commands. The rest are not drawn"));
	let mut items = Vec::with_capacity(values.len().min(MAX_COMMANDS));

	for (index, value) in values.into_iter().take(MAX_COMMANDS).enumerate() {
		match read_item(value) {
			Ok(item) => items.push(item),
			Err(error) => {
				problem.get_or_insert_with(|| {
					format!("Cannot draw Canvas command {}: {error}", index + 1)
				});
			}
		}
	}

	(items, problem)
}

/// 1つの命令を読む。
fn read_item(value: Value) -> Result<Item, String> {
	let opacity = match value.get("opacity") {
		None | Some(Value::Null) => 1.0,
		Some(opacity) => opacity.as_f64().ok_or("opacity is not a number")? as f32,
	};
	let raw = serde_json::from_value(value).map_err(|error| error.to_string())?;

	Ok(Item {
		opacity: opacity.clamp(0.0, 1.0),
		shape: read_shape(raw)?,
	})
}

/// 数と色を検証し、描く形にする。
fn read_shape(raw: Raw) -> Result<Shape, String> {
	Ok(match raw {
		Raw::Rect {
			x,
			y,
			width,
			height,
			radius,
			look,
		} => read_box(rounded(x, y, width, height, radius)?, look)?,
		Raw::Circle { x, y, radius, look } => {
			let side = length("radius", radius)? * 2.0;

			read_box(rounded(x - radius, y - radius, side, side, radius)?, look)?
		}
		Raw::Line {
			x1,
			y1,
			x2,
			y2,
			look,
		} => {
			let path = VectorPath(vec![
				PathSegment::Move(point(x1, y1)?),
				PathSegment::Line(point(x2, y2)?),
			]);

			outline(path, Rule::NonZero, look.read_line()?)
		}
		Raw::Polygon {
			points,
			closed,
			fill_rule,
			look,
		} => outline(
			polygon(&points, closed.unwrap_or(true))?,
			fill_rule,
			look.read()?,
		),
		Raw::Path { d, fill_rule, look } => outline(vector::parse(&d)?, fill_rule, look.read()?),
		Raw::Text {
			x,
			y,
			text,
			fill,
			size,
			weight,
			align,
		} => Shape::Text {
			at: point(x, y)?,
			text,
			ink: fill
				.as_deref()
				.map(ink)
				.transpose()?
				.unwrap_or(Ink::Current),
			size: size.map(|size| length("size", size)).transpose()?,
			weight: weight.map(|weight| weight.clamp(100, 900)),
			align,
		},
		Raw::Image {
			x,
			y,
			width,
			height,
			src,
			radius,
		} => Shape::Image {
			source: src,
			shape: rounded(x, y, width, height, radius)?,
		},
	})
}

/// 四角形と円を、塗りと線を持つ図形にする。
fn read_box(shape: RoundedRect, look: RawLook) -> Result<Shape, String> {
	let look = look.read()?;
	let stroke = match &look.stroke {
		None => None,
		Some((Paint::Solid(ink), stroke))
			if stroke.dash.is_empty() && (!shape.is_sharp() || keeps_corners(stroke)) =>
		{
			Some((ink.clone(), stroke.width))
		}
		// 破線、グラデーションの線、角を尖らせない線は、パスに沿って引く。
		Some(_) => return Ok(outline(vector::rounded_rect(&shape), Rule::NonZero, look)),
	};

	Ok(Shape::Box {
		shape,
		fill: look.fill,
		stroke,
	})
}

/// 直角の角が、尖ったまま残る線かを返す。
fn keeps_corners(stroke: &Stroke) -> bool {
	stroke.join == LineJoin::Miter && stroke.miter_limit >= std::f32::consts::SQRT_2
}

/// パスを、塗りと線を持つ図形にする。
fn outline(path: VectorPath, rule: Rule, look: Look) -> Shape {
	Shape::Path {
		path: Arc::new(path),
		rule: match rule {
			Rule::NonZero => FillRule::NonZero,
			Rule::EvenOdd => FillRule::EvenOdd,
		},
		fill: look.fill,
		stroke: look.stroke,
	}
}

/// 点を順に結ぶパスを作る。
fn polygon(points: &[[f32; 2]], is_closed: bool) -> Result<VectorPath, String> {
	let mut segments = Vec::with_capacity(points.len() + 1);

	for [x, y] in points {
		let to = point(*x, *y)?;

		segments.push(match segments.is_empty() {
			true => PathSegment::Move(to),
			false => PathSegment::Line(to),
		});
	}

	if segments.len() < 2 {
		return Err("points needs at least 2 points".to_owned());
	}

	if is_closed {
		segments.push(PathSegment::Close);
	}

	Ok(VectorPath(segments))
}

/// 角丸の四角形を作る。半径は、短い辺の半分までにする。
fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Result<RoundedRect, String> {
	let at = point(x, y)?;
	let (width, height) = (length("width", width)?, length("height", height)?);
	let radius = length("radius", radius)?.min(width.min(height) / 2.0);

	Ok(RoundedRect::even(
		Rect::new(at.x, at.y, width, height),
		radius,
	))
}

/// 座標を検証する。
fn point(x: f32, y: f32) -> Result<Point, String> {
	if x.abs() <= MAX_LENGTH && y.abs() <= MAX_LENGTH {
		return Ok(Point { x, y });
	}

	Err(format!(
		"Coordinates must be between -{MAX_LENGTH} and {MAX_LENGTH}"
	))
}

/// 長さを検証する。
fn length(name: &str, value: f32) -> Result<f32, String> {
	if (0.0..=MAX_LENGTH).contains(&value) {
		return Ok(value);
	}

	Err(format!("{name} must be between 0 and {MAX_LENGTH}"))
}
