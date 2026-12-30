//! 背景、枠線、影、変形など、見た目のプロパティ。

use std::rc::Rc;

use ruvo_platform::Transform;

use super::apply::{Applied, Context, color, four, keyword, side, single};
use super::apply_filter::filters;
use super::background::background;
use super::clip_path::clip_path;
use super::color_space;
use super::mask::{is_mask, mask};
use super::style::{Line, LineKind, ObjectFit, Shadow, Style, TransformOp};
use super::token::Tok;
use super::value::{Length, angle, limit_number};
use crate::space::Space;

const OBJECT_FIT: &[(&str, ObjectFit)] = &[
	("fill", ObjectFit::Fill),
	("contain", ObjectFit::Contain),
	("cover", ObjectFit::Cover),
	("none", ObjectFit::None),
	("scale-down", ObjectFit::ScaleDown),
];

/// 角の名前。`PaintStyle::radius` と同じ順。
pub(super) const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-right", "bottom-left"];

/// このファイルが扱うプロパティなら反映する。
pub fn apply(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	if name.starts_with("border") {
		return border(style, name, value, cx);
	}

	if name != "background-color" && name.starts_with("background")
		|| name == "-webkit-background-clip"
	{
		return background(style, name, value, cx).map(Applied::from);
	}

	let done = match name {
		"background-color" => single(value)
			.and_then(|token| Some((color(style, token)?, is_wide(style, token))))
			.map(|(value, wide)| {
				(style.paint.background, style.paint.wide_background) = (value, wide);
			}),
		"clip-path" | "-webkit-clip-path" => {
			clip_path(value, cx).map(|value| style.paint.clip_path = value.map(Rc::new))
		}
		name if is_mask(name) => return mask(style, name, value, cx).map(Applied::from),
		"filter" => filters(style, value, cx).map(|value| style.paint.filter = value),
		"backdrop-filter" | "-webkit-backdrop-filter" => {
			filters(style, value, cx).map(|value| style.paint.backdrop_filter = value)
		}
		"box-shadow" => shadows(style, value, cx).map(|value| style.paint.shadows = value),
		"opacity" => match value {
			[Tok::Percent(value)] => Some(*value),
			[token] => cx.units.number(token),
			_ => None,
		}
		.map(|value| style.paint.opacity = value.clamp(0.0, 1.0)),
		"transform" => transform(value, cx).map(|value| style.paint.transform = value),
		"translate" | "scale" => single_transform(name, value, cx).map(|value| match name {
			"scale" => style.paint.scale = value,
			_ => style.paint.translate = value,
		}),
		"rotate" => rotate(value).map(|value| style.paint.rotate = value),
		"transform-origin" => {
			let (place, depth) = match value {
				[x, y, z] => (&[x.clone(), y.clone()][..], cx.units.pixels(z)),
				value => (value, Some(0.0)),
			};

			(origin(place, cx).zip(depth)).map(|(place, depth)| {
				(style.paint.origin, style.paint.origin_depth) = (place, depth)
			})
		}
		"perspective-origin" => {
			origin(value, cx).map(|value| style.paint.perspective_origin = value)
		}
		"perspective" => single(value)
			.and_then(|token| match token.is("none") {
				true => Some(None),
				false => distance(token, cx).map(Some),
			})
			.map(|value| style.paint.perspective = value),
		"transform-style" => keyword(value, &[("flat", false), ("preserve-3d", true)])
			.map(|value| style.paint.keeps_depth = value),
		"backface-visibility" | "-webkit-backface-visibility" => {
			keyword(value, &[("visible", false), ("hidden", true)])
				.map(|value| style.paint.hides_back = value)
		}
		"z-index" => match value {
			[token] if token.is("auto") => Some(None),
			[token] => cx.units.number(token).map(|value| Some(value as i32)),
			_ => None,
		}
		.map(|value| style.paint.z_index = value),
		"-ruvo-top-layer" => keyword(value, &[("none", false), ("auto", true)])
			.map(|value| style.paint.top_layer = value),
		"-ruvo-backdrop" => keyword(value, &[("none", false), ("auto", true)])
			.map(|value| style.paint.page_fill = value),
		"object-fit" => keyword(value, OBJECT_FIT).map(|value| style.paint.object_fit = value),
		// 値は `cascade` が変数にして持つ。ここでは読めるかだけを確かめる。
		"accent-color" => single(value)
			.filter(|token| token.is("auto") || color(style, token).is_some())
			.map(|_| ()),
		"tint-color" => match value {
			[token] if token.is("none") => Some(None),
			[token] => color(style, token).map(Some),
			_ => None,
		}
		.map(|value| style.paint.tint_color = value),
		_ => return None,
	};

	Some(done.into())
}

/// 枠線と角丸のプロパティ。
fn border(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let part = name.strip_prefix("border").unwrap_or_default();
	let part = part.strip_prefix('-').unwrap_or(part);

	if let Some(corner) = part.strip_suffix("radius") {
		let done = match CORNERS
			.iter()
			.position(|name| corner.strip_suffix('-') == Some(name))
		{
			Some(corner) => match value {
				[both] => cx.positive(both).map(|radius| [radius; 2]),
				[across, down] => cx
					.positive(across)
					.zip(cx.positive(down))
					.map(<[_; 2]>::from),
				_ => None,
			}
			.map(|radius| style.paint.radius[corner] = radius),
			None if corner.is_empty() => corners(value, cx).map(|all| style.paint.radius = all),
			None => return None,
		};

		return Some(done.into());
	}

	let (sides, kind) = border_part(part)?;
	let done = match kind {
		"" => border_shorthand(style, &sides, value, cx),
		"width" => four(value, |token| cx.line_width(token)).map(|all| {
			for side in sides {
				style.layout.set_border(side, |line| line.width = all[side]);
			}
		}),
		"color" => four(value, |token| {
			Some((color(style, token)?, is_wide(style, token)))
		})
		.map(|all| {
			for side in sides {
				style.paint.border_color[side] = Some(all[side].0);
				style.paint.wide_border[side] = all[side].1;
			}
		}),
		"style" => four(value, line_style).map(|all| {
			for side in sides {
				style
					.layout
					.set_border(side, |line| (line.visible, line.kind) = all[side]);
			}
		}),
		_ => return None,
	};

	Some(done.into())
}

/// `top-width` や `color` のような、`border-` の後を、辺の番号と種類に分ける。
pub(super) fn border_part(part: &str) -> Option<(Vec<usize>, &str)> {
	Some(match part.split_once('-') {
		Some((first, kind)) => (vec![side(first)?], kind),
		None => match side(part) {
			Some(side) => (vec![side], ""),
			None => (vec![0, 1, 2, 3], part),
		},
	})
}

/// 角丸の半径を、左上から時計回りに読む。`/` の後は縦の半径。
pub(super) fn corners(value: &[Tok], cx: &Context<'_>) -> Option<[[Length; 2]; 4]> {
	let read = |part: &[Tok]| four(part, |token| cx.positive(token));
	let mut parts = value.split(|token| *token == Tok::Delim('/'));
	let across = read(parts.next()?)?;
	let down = match parts.next() {
		Some(part) => read(part)?,
		None => across,
	};

	(parts.next().is_none()).then(|| std::array::from_fn(|corner| [across[corner], down[corner]]))
}

/// 途中の値を Oklab で混ぜる書き方の色かを返す。`currentColor` は文字の色の書き方に従う。
pub(super) fn is_wide(style: &Style, token: &Tok) -> bool {
	match token.is("currentcolor") {
		true => style.text.wide_color,
		false => color_space::oklab_mixed(token).is_some(),
	}
}

/// 線を描くかどうかと、線の種類を読む。
pub(super) fn line_style(token: &Tok) -> Option<(bool, LineKind)> {
	const KINDS: &[(&str, (bool, LineKind))] = &[
		("none", (false, LineKind::Solid)),
		("hidden", (false, LineKind::Solid)),
		("solid", (true, LineKind::Solid)),
		("dashed", (true, LineKind::Dashed)),
		("dotted", (true, LineKind::Dotted)),
		("double", (true, LineKind::Double)),
		("groove", (true, LineKind::Groove)),
		("ridge", (true, LineKind::Ridge)),
		("inset", (true, LineKind::Inset)),
		("outset", (true, LineKind::Outset)),
	];

	keyword(std::slice::from_ref(token), KINDS)
}

/// `border: 1px solid 色` を読む。
fn border_shorthand(
	style: &mut Style,
	sides: &[usize],
	value: &[Tok],
	cx: &Context<'_>,
) -> Option<()> {
	let (mut line, mut paint) = (Line::default(), None);
	let mut wide = style.text.wide_color;

	for token in value {
		if let Some(style) = line_style(token) {
			(line.visible, line.kind) = style;
		} else if let Some(value) = cx.line_width(token) {
			line.width = value;
		} else {
			paint = Some(color(style, token)?);
			wide = is_wide(style, token);
		}
	}

	for side in sides {
		style.layout.set_border(*side, |old| *old = line);
		style.paint.border_color[*side] = paint;
		style.paint.wide_border[*side] = wide;
	}

	(!value.is_empty()).then_some(())
}

/// 影の一覧を読む。`inset` には対応しない。
fn shadows(style: &Style, value: &[Tok], cx: &Context<'_>) -> Option<Vec<Shadow>> {
	if single(value).is_some_and(|token| token.is("none")) {
		return Some(Vec::new());
	}

	value
		.split(|token| *token == Tok::Comma)
		.map(|part| {
			let mut lengths = Vec::new();
			let (mut paint, mut wide) = (style.color(), style.text.wide_color);

			for token in part {
				match cx.units.pixels(token) {
					Some(length) => lengths.push(length),
					None => {
						paint = color(style, token)?;
						wide = is_wide(style, token);
					}
				}
			}

			let at = |index: usize| lengths.get(index).copied().unwrap_or(0.0);

			((2..=4).contains(&lengths.len()) && at(2) >= 0.0).then(|| Shadow {
				x: at(0),
				y: at(1),
				blur: at(2),
				spread: at(3),
				color: paint,
				wide,
			})
		})
		.collect()
}

/// `transform` の関数の並びを読む。
fn transform(value: &[Tok], cx: &Context<'_>) -> Option<Vec<TransformOp>> {
	if single(value).is_some_and(|token| token.is("none")) {
		return Some(Vec::new());
	}

	value
		.iter()
		.map(|token| match token {
			Tok::Func(name, args) => transform_op(name, args, cx),
			_ => None,
		})
		.collect()
}

/// `translate` と `scale` の値を、同じ名前の変形の関数として読む。
fn single_transform(name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Vec<TransformOp>> {
	if single(value).is_some_and(|token| token.is("none")) {
		return Some(Vec::new());
	}

	let name = match value.len() {
		3 => format!("{name}3d"),
		_ => name.to_owned(),
	};

	transform_op(&name, value, cx).map(|op| vec![op])
}

/// `rotate` の値を読む。軸は、角度の前にも後にも書ける。
fn rotate(value: &[Tok]) -> Option<Vec<TransformOp>> {
	let (turn, axis) = match value {
		[token] if token.is("none") => return Some(Vec::new()),
		value => match (value.first().and_then(angle), value.last().and_then(angle)) {
			// `0` は軸の成分にも書けるので、単位のある方を角度とみなす。
			(_, Some(turn)) if !matches!(value.last(), Some(Tok::Number(_))) => {
				(turn, &value[..value.len() - 1])
			}
			(Some(turn), _) => (turn, &value[1..]),
			(None, Some(turn)) => (turn, &value[..value.len() - 1]),
			(None, None) => return None,
		},
	};
	let axis = match axis {
		[] => return Some(vec![TransformOp::Rotate(turn)]),
		[token] => match token.ident()? {
			"x" => [1.0, 0.0, 0.0],
			"y" => [0.0, 1.0, 0.0],
			"z" => return Some(vec![TransformOp::Rotate(turn)]),
			_ => return None,
		},
		[Tok::Number(x), Tok::Number(y), Tok::Number(z)] => [*x, *y, *z],
		_ => return None,
	};

	Some(vec![TransformOp::Turn(axis, turn)])
}

/// 視点までの距離を読む。1ピクセルより近い視点は、1ピクセルとして扱う。
fn distance(token: &Tok, cx: &Context<'_>) -> Option<f32> {
	(cx.units.pixels(token))
		.filter(|length| *length >= 0.0)
		.map(|length| length.max(1.0))
}

/// 変形の関数を1つ読む。
fn transform_op(name: &str, args: &[Tok], cx: &Context<'_>) -> Option<TransformOp> {
	let args: Vec<&Tok> = args.iter().filter(|token| **token != Tok::Comma).collect();
	let length = |index: usize| {
		args.get(index)
			.map_or(Some(Length::ZERO), |t| cx.units.length(t))
	};
	let depth = |index: usize| args.get(index).and_then(|token| cx.units.pixels(token));
	let number = |index: usize| {
		args.get(index).and_then(|token| match token {
			Tok::Percent(value) => Some(limit_number(*value)),
			token => cx.units.number(token),
		})
	};
	let turn = |index: usize| args.get(index).and_then(|token| angle(token));

	Some(match (name, args.len()) {
		("translate", 1 | 2) => TransformOp::Translate(length(0)?, length(1)?, 0.0),
		("translatex", 1) => TransformOp::Translate(length(0)?, Length::ZERO, 0.0),
		("translatey", 1) => TransformOp::Translate(Length::ZERO, length(0)?, 0.0),
		("translatez", 1) => TransformOp::Translate(Length::ZERO, Length::ZERO, depth(0)?),
		("translate3d", 3) => TransformOp::Translate(length(0)?, length(1)?, depth(2)?),
		("scale", 1) => TransformOp::Scale(number(0)?, number(0)?, 1.0),
		("scale", 2) => TransformOp::Scale(number(0)?, number(1)?, 1.0),
		("scalex", 1) => TransformOp::Scale(number(0)?, 1.0, 1.0),
		("scaley", 1) => TransformOp::Scale(1.0, number(0)?, 1.0),
		("scalez", 1) => TransformOp::Scale(1.0, 1.0, number(0)?),
		("scale3d", 3) => TransformOp::Scale(number(0)?, number(1)?, number(2)?),
		("rotate" | "rotatez", 1) => TransformOp::Rotate(turn(0)?),
		("rotatex", 1) => TransformOp::Turn([1.0, 0.0, 0.0], turn(0)?),
		("rotatey", 1) => TransformOp::Turn([0.0, 1.0, 0.0], turn(0)?),
		("rotate3d", 4) => TransformOp::Turn([number(0)?, number(1)?, number(2)?], turn(3)?),
		("skew", 1) => TransformOp::Skew(turn(0)?, 0.0),
		("skew", 2) => TransformOp::Skew(turn(0)?, turn(1)?),
		("skewx", 1) => TransformOp::Skew(turn(0)?, 0.0),
		("skewy", 1) => TransformOp::Skew(0.0, turn(0)?),
		("perspective", 1) => TransformOp::Perspective(match args[0].is("none") {
			true => 0.0,
			false => 1.0 / distance(args[0], cx)?,
		}),
		("matrix", 6) => {
			let mut matrix = [0.0; 6];

			for (index, value) in matrix.iter_mut().enumerate() {
				*value = number(index)?;
			}

			TransformOp::Matrix(Transform(matrix))
		}
		("matrix3d", 16) => {
			let mut matrix = [0.0; 16];

			for (index, value) in matrix.iter_mut().enumerate() {
				*value = number(index)?;
			}

			TransformOp::Space(Space(matrix))
		}
		_ => return None,
	})
}

/// `transform-origin` と `perspective-origin` の、横と縦の位置を読む。
fn origin(value: &[Tok], cx: &Context<'_>) -> Option<[Length; 2]> {
	let mut origin = [Length::percent(0.5); 2];

	for (index, token) in value.iter().enumerate() {
		let (axis, length) = match token.ident() {
			Some("left") => (0, Length::ZERO),
			Some("right") => (0, Length::percent(1.0)),
			Some("top") => (1, Length::ZERO),
			Some("bottom") => (1, Length::percent(1.0)),
			Some("center") => continue,
			_ => (index, cx.units.length(token)?),
		};

		*origin.get_mut(axis)? = length;
	}

	(!value.is_empty()).then_some(origin)
}
