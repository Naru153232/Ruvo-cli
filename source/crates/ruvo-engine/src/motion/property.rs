//! 途中の値を計算できるプロパティの一覧。

use std::rc::Rc;

use ruvo_platform::{Color, Transform};

use super::matrix::mix_matrix;
use crate::css::background::BackgroundSize;
use crate::css::color_space::mix_oklab;
use crate::css::style::{Shadow, Style, TextShade, TransformMix, TransformOp};
use crate::css::value::Length;
use crate::space::{Space, mix_space};

/// 途中の値を計算できる値。
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
	Number(f32),
	/// `None` は `auto` や `currentColor`。途中の値は作れない。
	Length(Option<Length>),
	/// 後ろの値は、Oklab で混ぜる書き方で指定したか。
	Color(Option<Color>, bool),
	/// 横と縦の長さの一覧。
	Points(Vec<[Length; 2]>),
	Transform(Vec<TransformOp>),
	Shadows(Vec<Shadow>),
}

/// 1つのプロパティの読み書き。
pub struct Property {
	pub name: &'static str,
	pub get: fn(&Style) -> Value,
	pub set: fn(&mut Style, Value),
}

/// 値の種類ごとに、読み書きの関数を作る。
macro_rules! property {
	($name:literal, Color, [$($path:tt)+], [$($wide:tt)+]) => {
		Property {
			name: $name,
			get: |style| Value::Color(style.$($path)+, style.$($wide)+),
			set: |style, value| {
				if let Value::Color(value, wide) = value {
					style.$($path)+ = value;
					style.$($wide)+ = wide;
				}
			},
		}
	};
	($name:literal, some Color, [$($path:tt)+], [$($wide:tt)+]) => {
		Property {
			name: $name,
			get: |style| Value::Color(Some(style.$($path)+), style.$($wide)+),
			set: |style, value| {
				if let Value::Color(Some(value), wide) = value {
					style.$($path)+ = value;
					style.$($wide)+ = wide;
				}
			},
		}
	};
	($name:literal, $kind:ident, $($path:tt)+) => {
		Property {
			name: $name,
			get: |style| Value::$kind(style.$($path)+.clone()),
			set: |style, value| {
				if let Value::$kind(value) = value {
					style.$($path)+ = value;
				}
			},
		}
	};
	($name:literal, some $kind:ident, $($path:tt)+) => {
		Property {
			name: $name,
			get: |style| Value::$kind(Some(style.$($path)+)),
			set: |style, value| {
				if let Value::$kind(Some(value)) = value {
					style.$($path)+ = value;
				}
			},
		}
	};
}

pub const PROPERTIES: &[Property] = &[
	property!("opacity", Number, paint.opacity),
	property!("transform", Transform, paint.transform),
	property!("translate", Transform, paint.translate),
	property!("rotate", Transform, paint.rotate),
	property!("scale", Transform, paint.scale),
	property!("background-color", some Color, [paint.background], [paint.wide_background]),
	Property {
		name: "background-position",
		get: |style| match &style.paint.backgrounds {
			Some(value) if !value.positions.is_empty() => Value::Points(value.positions.clone()),
			_ => Value::Points(vec![Default::default()]),
		},
		set: |style, value| {
			if let Value::Points(points) = value {
				(style.paint).edit_backgrounds(|value| value.positions = points);
			}
		},
	},
	Property {
		name: "background-size",
		get: |style| {
			let sizes = style.paint.backgrounds.as_ref().map(|value| &value.sizes);
			let lengths = sizes.into_iter().flatten().map(|size| match size {
				BackgroundSize::Lengths([Some(across), Some(down)]) => Some([*across, *down]),
				_ => None,
			});
			let lengths: Option<Vec<_>> = lengths.collect();

			// `auto` や `cover` との間の値は作れない。
			match lengths.filter(|lengths| !lengths.is_empty()) {
				Some(lengths) => Value::Points(lengths),
				None => Value::Length(None),
			}
		},
		set: |style, value| {
			if let Value::Points(points) = value {
				let sizes = points
					.into_iter()
					.map(|size| BackgroundSize::Lengths(size.map(Some)));

				(style.paint).edit_backgrounds(|value| value.sizes = sizes.collect());
			}
		},
	},
	property!("color", some Color, [text.font.color], [text.wide_color]),
	property!("box-shadow", Shadows, paint.shadows),
	Property {
		name: "text-shadow",
		get: |style| {
			let shadows = style.text.shadows.iter();

			Value::Shadows(shadows.map(|shade| shade.resolved(&style.text)).collect())
		},
		set: |style, value| {
			if let Value::Shadows(shadows) = value {
				let shades = shadows.into_iter().map(|shadow| TextShade {
					shadow,
					follows: false,
				});

				style.text.shadows = shades.collect();
			}
		},
	},
	property!("width", Length, layout.width),
	property!("height", Length, layout.height),
	property!("min-width", Length, layout.min_width),
	property!("min-height", Length, layout.min_height),
	property!("max-width", Length, layout.max_width),
	property!("max-height", Length, layout.max_height),
	property!("flex-basis", Length, layout.basis),
	property!("flex-grow", Number, layout.grow),
	property!("flex-shrink", Number, layout.shrink),
	property!("row-gap", some Length, layout.row_gap),
	property!("column-gap", some Length, layout.column_gap),
	property!("top", Length, layout.inset[0]),
	property!("right", Length, layout.inset[1]),
	property!("bottom", Length, layout.inset[2]),
	property!("left", Length, layout.inset[3]),
	property!("margin-top", Length, layout.margin[0]),
	property!("margin-right", Length, layout.margin[1]),
	property!("margin-bottom", Length, layout.margin[2]),
	property!("margin-left", Length, layout.margin[3]),
	property!("padding-top", some Length, layout.padding[0]),
	property!("padding-right", some Length, layout.padding[1]),
	property!("padding-bottom", some Length, layout.padding[2]),
	property!("padding-left", some Length, layout.padding[3]),
	property!("border-top-width", Number, layout.border[0]),
	property!("border-right-width", Number, layout.border[1]),
	property!("border-bottom-width", Number, layout.border[2]),
	property!("border-left-width", Number, layout.border[3]),
	property!(
		"border-top-color",
		Color,
		[paint.border_color[0]],
		[paint.wide_border[0]]
	),
	property!(
		"border-right-color",
		Color,
		[paint.border_color[1]],
		[paint.wide_border[1]]
	),
	property!(
		"border-bottom-color",
		Color,
		[paint.border_color[2]],
		[paint.wide_border[2]]
	),
	property!(
		"border-left-color",
		Color,
		[paint.border_color[3]],
		[paint.wide_border[3]]
	),
	property!("border-top-left-radius", some Length, paint.radius[0][0]),
	property!("border-top-left-radius", some Length, paint.radius[0][1]),
	property!("border-top-right-radius", some Length, paint.radius[1][0]),
	property!("border-top-right-radius", some Length, paint.radius[1][1]),
	property!("border-bottom-right-radius", some Length, paint.radius[2][0]),
	property!("border-bottom-right-radius", some Length, paint.radius[2][1]),
	property!("border-bottom-left-radius", some Length, paint.radius[3][0]),
	property!("border-bottom-left-radius", some Length, paint.radius[3][1]),
	property!("transform-origin", some Length, paint.origin[0]),
	property!("transform-origin", some Length, paint.origin[1]),
	property!("transform-origin", Number, paint.origin_depth),
	property!("perspective-origin", some Length, paint.perspective_origin[0]),
	property!("perspective-origin", some Length, paint.perspective_origin[1]),
	Property {
		name: "perspective",
		get: |style| match style.paint.perspective {
			Some(distance) => Value::Number(distance),
			// `none` との間の値は作れない。
			None => Value::Length(None),
		},
		set: |style, value| {
			if let Value::Number(distance) = value {
				style.paint.perspective = Some(distance);
			}
		},
	},
	property!("font-size", Number, text.font.size),
	property!("letter-spacing", Number, text.font.letter_spacing),
];

/// `written` と書いた指定が、`property` に効くかを返す。
pub fn covers(written: &str, property: &str) -> bool {
	let part = |suffix: &str| property.starts_with("border-") && property.ends_with(suffix);

	match written {
		"all" => true,
		// `-origin` で終わるのは、別のプロパティ。
		"transform" | "perspective" => property == written,
		"inset" => matches!(property, "top" | "right" | "bottom" | "left"),
		"gap" => matches!(property, "row-gap" | "column-gap"),
		"border-color" => part("-color"),
		"border-width" => part("-width"),
		"border-radius" => part("-radius"),
		"border" => part("-color") || part("-width"),
		_ => property
			.strip_prefix(written)
			.is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
	}
}

/// 2つの数の間を返す。
fn lerp(a: f32, b: f32, t: f32) -> f32 {
	a + (b - a) * t
}

/// 2つの値の間を返す。計算できない組み合わせは `None`。
pub fn mix(a: &Value, b: &Value, t: f32) -> Option<Value> {
	Some(match (a, b) {
		(Value::Number(a), Value::Number(b)) => Value::Number(lerp(*a, *b, t)),
		(Value::Length(Some(a)), Value::Length(Some(b))) => Value::Length(Some(a.mix(*b, t))),
		(Value::Color(Some(a), first), Value::Color(Some(b), last)) => {
			let wide = *first || *last;

			Value::Color(Some(mix_written(*a, *b, t, wide)), wide)
		}
		(Value::Points(a), Value::Points(b)) if a.len() == b.len() => {
			let pairs = a.iter().zip(b);

			Value::Points(
				pairs
					.map(|([x, y], [to_x, to_y])| [x.mix(*to_x, t), y.mix(*to_y, t)])
					.collect(),
			)
		}
		(Value::Transform(a), Value::Transform(b)) => Value::Transform(mix_transform(a, b, t)),
		(Value::Shadows(a), Value::Shadows(b)) => Value::Shadows(mix_shadows(a, b, t)),
		_ => return None,
	})
}

/// アルファを乗算してから色を混ぜる。透明な色に引きずられて濁るのを防ぐ。
pub fn mix_color(a: Color, b: Color, t: f32) -> Color {
	let alpha = lerp(a.a, b.a, t);

	if alpha <= 0.0 {
		return Color::TRANSPARENT;
	}

	let channel = |x: f32, y: f32| lerp(x * a.a, y * b.a, t) / alpha;

	Color::rgba(
		channel(a.r, b.r),
		channel(a.g, b.g),
		channel(a.b, b.b),
		alpha,
	)
}

/// 書き方に合わせて色を混ぜる。`wide` なら、ブラウザと同じように Oklab で混ぜる。
fn mix_written(a: Color, b: Color, t: f32, wide: bool) -> Color {
	match wide {
		true => mix_oklab(a, b, t),
		false => mix_color(a, b, t),
	}
}

/// 何も変えない、同じ種類の変形を返す。
fn neutral(op: &TransformOp) -> TransformOp {
	match op {
		TransformOp::Translate(..) => TransformOp::Translate(Length::ZERO, Length::ZERO, 0.0),
		TransformOp::Scale(..) => TransformOp::Scale(1.0, 1.0, 1.0),
		TransformOp::Rotate(_) => TransformOp::Rotate(0.0),
		TransformOp::Turn(axis, _) => TransformOp::Turn(*axis, 0.0),
		TransformOp::Skew(..) => TransformOp::Skew(0.0, 0.0),
		TransformOp::Matrix(_) | TransformOp::Mix(_) => TransformOp::Matrix(Transform::IDENTITY),
		TransformOp::Space(_) => TransformOp::Space(Space::IDENTITY),
		TransformOp::Perspective(_) => TransformOp::Perspective(0.0),
	}
}

/// 回転の軸と角度を返す。回転でなければ `None`。
fn turn_of(op: &TransformOp) -> Option<([f32; 3], f32)> {
	match op {
		TransformOp::Rotate(angle) => Some(([0.0, 0.0, 1.0], *angle)),
		TransformOp::Turn(axis, angle) => Some((*axis, *angle)),
		_ => None,
	}
}

/// 要素の大きさによらない行列を返す。行列で書いた変形でなければ `None`。
fn space_of(op: &TransformOp) -> Option<Space> {
	match op {
		TransformOp::Matrix(matrix) => Some((*matrix).into()),
		TransformOp::Space(space) => Some(*space),
		_ => None,
	}
}

/// 軸のまわりの2つの回転の間を返す。軸が違えば、四元数で混ぜる。
fn mix_turn((axis, a): ([f32; 3], f32), (to, b): ([f32; 3], f32), t: f32) -> TransformOp {
	let is_still = |angle: f32| angle == 0.0;

	// 回っていない側の軸は、もう片方に合わせる。
	if axis == to || is_still(b) {
		return TransformOp::Turn(axis, lerp(a, b, t));
	}

	if is_still(a) {
		return TransformOp::Turn(to, lerp(a, b, t));
	}

	TransformOp::Space(mix_space(&Space::rotate(axis, a), &Space::rotate(to, b), t))
}

/// 同じ種類の変形を混ぜる。種類が違えば `None`。
fn mix_op(from: &TransformOp, to: &TransformOp, t: f32) -> Option<TransformOp> {
	Some(match (from, to) {
		(TransformOp::Translate(a, b, near), TransformOp::Translate(c, d, far)) => {
			TransformOp::Translate(a.mix(*c, t), b.mix(*d, t), lerp(*near, *far, t))
		}
		(TransformOp::Scale(a, b, near), TransformOp::Scale(c, d, far)) => {
			TransformOp::Scale(lerp(*a, *c, t), lerp(*b, *d, t), lerp(*near, *far, t))
		}
		(TransformOp::Rotate(a), TransformOp::Rotate(b)) => TransformOp::Rotate(lerp(*a, *b, t)),
		(TransformOp::Skew(a, b), TransformOp::Skew(c, d)) => {
			TransformOp::Skew(lerp(*a, *c, t), lerp(*b, *d, t))
		}
		(TransformOp::Matrix(a), TransformOp::Matrix(b)) => {
			TransformOp::Matrix(mix_matrix(a, b, t))
		}
		(TransformOp::Perspective(a), TransformOp::Perspective(b)) => {
			TransformOp::Perspective(lerp(*a, *b, t))
		}
		_ => match (space_of(from), space_of(to)) {
			(Some(a), Some(b)) => TransformOp::Space(mix_space(&a, &b, t)),
			_ => mix_turn(turn_of(from)?, turn_of(to)?, t),
		},
	})
}

/// 同じ順に並んだ変形を1つずつ混ぜる。短い方は、何も変えない変形で補う。
/// 種類の違う変形があれば、そこから後ろをまとめて1つの行列として混ぜる。
fn mix_transform(a: &[TransformOp], b: &[TransformOp], t: f32) -> Vec<TransformOp> {
	let mut mixed = Vec::new();

	for index in 0..a.len().max(b.len()) {
		let op = match (a.get(index), b.get(index)) {
			(Some(from), Some(to)) => mix_op(from, to, t),
			(Some(from), None) => mix_op(from, &neutral(from), t),
			(None, Some(to)) => mix_op(&neutral(to), to, t),
			(None, None) => unreachable!("長い方の範囲だけを調べる"),
		};

		match op {
			Some(op) => mixed.push(op),
			None => {
				let rest = |ops: &[TransformOp]| ops.get(index..).unwrap_or_default().to_vec();

				// 端では元の並びをそのまま使い、丸めの違いを出さない。
				if t == 0.0 {
					mixed.extend(rest(a));
				} else if t == 1.0 {
					mixed.extend(rest(b));
				} else {
					mixed.push(TransformOp::Mix(Rc::new(TransformMix {
						from: rest(a),
						to: rest(b),
						at: t,
					})));
				}

				break;
			}
		}
	}

	mixed
}

/// 影を1つずつ混ぜる。足りない影は、広がりのない透明な影で補う。
fn mix_shadows(a: &[Shadow], b: &[Shadow], t: f32) -> Vec<Shadow> {
	let clear = Shadow {
		x: 0.0,
		y: 0.0,
		blur: 0.0,
		spread: 0.0,
		color: Color::TRANSPARENT,
		wide: false,
	};

	(0..a.len().max(b.len()))
		.map(|index| {
			let (from, to) = match (a.get(index), b.get(index)) {
				(Some(from), Some(to)) => (*from, *to),
				(Some(from), None) => (*from, clear),
				(None, Some(to)) => (clear, *to),
				(None, None) => unreachable!("長い方の範囲だけを調べる"),
			};

			let wide = from.wide || to.wide;

			Shadow {
				x: lerp(from.x, to.x, t),
				y: lerp(from.y, to.y, t),
				blur: lerp(from.blur, to.blur, t),
				spread: lerp(from.spread, to.spread, t),
				color: mix_written(from.color, to.color, t, wide),
				wide,
			}
		})
		.collect()
}
