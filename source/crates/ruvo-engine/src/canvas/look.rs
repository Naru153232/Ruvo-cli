//! `canvas` の図形の、塗る色、グラデーション、線の引き方を読む。

use std::rc::Rc;

use ruvo_platform::{Brush, Color, LineCap, LineJoin, Point, Size, Stroke};
use serde::Deserialize;
use serde_json::Value;

use super::{length, point};
use crate::css::style::Style;
use crate::css::{token, value};

/// 線の太さの既定値。
const LINE_WIDTH: f32 = 1.0;
/// 尖らせる角の長さの上限。SVGの既定値と同じ。
const MITER_LIMIT: f32 = 4.0;
/// 1つのグラデーションに使える色の数。
const MAX_STOPS: usize = 256;
/// 破線の1回の繰り返しに使える長さの数。
const MAX_DASHES: usize = 32;
/// 破線の1回の繰り返しの長さの下限。細かすぎる線で描画が止まらないようにする。
const MIN_DASH: f32 = 1.0;

/// 1色の塗り。要素の文字の色と CSS の変数は、描くときに決まる。
#[derive(Clone)]
pub enum Ink {
	Current,
	Fixed(Color),
	/// `var()` を含む色。アプリの CSS で変えられる。
	Var(Rc<[token::Tok]>),
}

impl Ink {
	/// 要素のスタイルから使う色を決める。変数の値が色でなければ描かない。
	pub fn color(&self, style: &Style) -> Color {
		match self {
			Self::Current => style.color(),
			Self::Fixed(color) => *color,
			Self::Var(tokens) => token::expand_vars(tokens, &style.text.vars)
				.and_then(|tokens| match &tokens[..] {
					[token] => value::color(token, style.color()),
					_ => None,
				})
				.unwrap_or(Color::TRANSPARENT),
		}
	}
}

/// 図形の塗り方。座標は要素の中の位置。
pub enum Paint {
	Solid(Ink),
	Linear {
		from: Point,
		to: Point,
		stops: Vec<(f32, Ink)>,
	},
	Radial {
		center: Point,
		radius: f32,
		stops: Vec<(f32, Ink)>,
	},
}

impl Paint {
	/// 描画命令の塗り方にする。`origin` は、要素の原点に足す位置。
	pub fn brush(&self, style: &Style, origin: Point) -> Brush {
		let moved = |point: Point| Point {
			x: point.x + origin.x,
			y: point.y + origin.y,
		};
		let colors = |stops: &[(f32, Ink)]| {
			stops
				.iter()
				.map(|(offset, ink)| (*offset, ink.color(style)))
				.collect()
		};
		// 長さのないグラデーションは、CSSと同じく最後の色で塗る。
		let last = |stops: &[(f32, Ink)]| {
			let color = stops.last().map(|(_, ink)| ink.color(style));

			Brush::Solid(color.unwrap_or_default())
		};

		match self {
			Self::Solid(ink) => Brush::Solid(ink.color(style)),
			Self::Linear { from, to, stops } if from == to => last(stops),
			Self::Linear { from, to, stops } => Brush::Linear {
				from: moved(*from),
				to: moved(*to),
				stops: colors(stops),
			},
			Self::Radial { radius, stops, .. } if *radius <= 0.0 => last(stops),
			Self::Radial {
				center,
				radius,
				stops,
			} => Brush::Radial {
				center: moved(*center),
				radii: Size {
					width: *radius,
					height: *radius,
				},
				stops: colors(stops),
			},
		}
	}
}

/// 検証の済んだ、図形の塗りと線。
pub struct Look {
	pub fill: Option<Paint>,
	pub stroke: Option<(Paint, Stroke)>,
}

/// SDKから届いた形のままの、塗りと線。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawLook {
	fill: Option<Value>,
	stroke: Option<Value>,
	line_width: Option<f32>,
	cap: Option<Cap>,
	join: Option<Join>,
	dash: Option<Vec<f32>>,
}

/// 線の端の形。
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Cap {
	Butt,
	Round,
	Square,
}

/// 線の角の形。
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Join {
	Miter,
	Round,
	Bevel,
}

/// SDKから届いた形のままのグラデーション。
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RawGradient {
	Linear {
		x1: f32,
		y1: f32,
		x2: f32,
		y2: f32,
		stops: Vec<RawStop>,
	},
	Radial {
		x: f32,
		y: f32,
		radius: f32,
		stops: Vec<RawStop>,
	},
}

/// グラデーションの1つの色。
#[derive(Deserialize)]
struct RawStop {
	offset: f32,
	color: String,
}

impl RawLook {
	/// 塗りと線を読む。どちらの指定もなければ、要素の文字の色で塗る。
	pub fn read(self) -> Result<Look, String> {
		let mut fill = paint(self.fill.as_ref())?;
		let stroke = match paint(self.stroke.as_ref())? {
			Some(paint) => Some((paint, self.stroke()?)),
			None => None,
		};

		if fill.is_none() && stroke.is_none() {
			fill = Some(Paint::Solid(Ink::Current));
		}

		Ok(Look { fill, stroke })
	}

	/// 線だけを読む。色の指定がなければ、要素の文字の色で引く。
	pub fn read_line(self) -> Result<Look, String> {
		let paint = paint(self.stroke.as_ref())?.unwrap_or(Paint::Solid(Ink::Current));

		Ok(Look {
			fill: None,
			stroke: Some((paint, self.stroke()?)),
		})
	}

	/// 線の引き方を検証する。
	fn stroke(&self) -> Result<Stroke, String> {
		let width = self.line_width.unwrap_or(LINE_WIDTH);

		Ok(Stroke {
			width: length("lineWidth", width)?,
			cap: match self.cap {
				None | Some(Cap::Butt) => LineCap::Butt,
				Some(Cap::Round) => LineCap::Round,
				Some(Cap::Square) => LineCap::Square,
			},
			join: match self.join {
				None | Some(Join::Miter) => LineJoin::Miter,
				Some(Join::Round) => LineJoin::Round,
				Some(Join::Bevel) => LineJoin::Bevel,
			},
			miter_limit: MITER_LIMIT,
			dash: dash(self.dash.as_deref().unwrap_or_default())?,
			dash_offset: 0.0,
		})
	}
}

/// 破線を検証する。奇数個なら、Canvas 2DやSVGと同じく2回繰り返して偶数個にする。
fn dash(lengths: &[f32]) -> Result<Vec<f32>, String> {
	if lengths.is_empty() {
		return Ok(Vec::new());
	}

	if lengths.len() > MAX_DASHES {
		return Err(format!("dash accepts up to {MAX_DASHES} lengths"));
	}

	for value in lengths {
		length("dash", *value)?;
	}

	if lengths.iter().sum::<f32>() < MIN_DASH {
		return Err(format!("The dash total must be {MIN_DASH} or more"));
	}

	let count = 1 + lengths.len() % 2;

	Ok(lengths.repeat(count))
}

/// 色かグラデーションを読む。
fn paint(value: Option<&Value>) -> Result<Option<Paint>, String> {
	let gradient = match value {
		None | Some(Value::Null) => return Ok(None),
		Some(Value::String(text)) => return ink(text).map(|ink| Some(Paint::Solid(ink))),
		Some(value) => RawGradient::deserialize(value)
			.map_err(|error| format!("Cannot read the gradient: {error}"))?,
	};

	Ok(Some(match gradient {
		RawGradient::Linear {
			x1,
			y1,
			x2,
			y2,
			stops,
		} => Paint::Linear {
			from: point(x1, y1)?,
			to: point(x2, y2)?,
			stops: read_stops(&stops)?,
		},
		RawGradient::Radial {
			x,
			y,
			radius,
			stops,
		} => Paint::Radial {
			center: point(x, y)?,
			radius: length("radius", radius)?,
			stops: read_stops(&stops)?,
		},
	}))
}

/// グラデーションの色を検証する。
fn read_stops(stops: &[RawStop]) -> Result<Vec<(f32, Ink)>, String> {
	if !(2..=MAX_STOPS).contains(&stops.len()) {
		return Err(format!("A gradient needs 2 to {MAX_STOPS} colors"));
	}

	let mut previous = 0.0;
	let mut result = Vec::with_capacity(stops.len());

	for stop in stops {
		if !(previous..=1.0).contains(&stop.offset) {
			return Err("Gradient offsets must ascend from 0 to 1".to_owned());
		}

		previous = stop.offset;
		result.push((stop.offset, ink(&stop.color)?));
	}

	Ok(result)
}

/// CSSの書き方の色を読む。
pub fn ink(text: &str) -> Result<Ink, String> {
	if text.trim().eq_ignore_ascii_case("currentcolor") {
		return Ok(Ink::Current);
	}

	let tokens = token::tokenize(text);

	if let Some(tokens) = &tokens
		&& token::has_var(tokens)
	{
		return Ok(Ink::Var(tokens.as_slice().into()));
	}

	let color = match tokens.as_deref() {
		Some([token]) => value::color(token, Color::BLACK),
		_ => None,
	};

	color
		.map(Ink::Fixed)
		.ok_or_else(|| format!("Cannot read the color: {text}"))
}
