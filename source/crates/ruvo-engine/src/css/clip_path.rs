//! `clip-path` の値。形は、要素の大きさが決まってから描画と当たり判定で求める。

use std::sync::Arc;

use ruvo_platform::{FillRule, VectorPath};

use super::apply::{Context, four, keyword, single};
use super::background::position;
use super::token::Tok;
use super::value::Length;
use crate::vector;

/// 計算済みの `clip-path`。
#[derive(Debug, Clone, PartialEq)]
pub struct ClipPath {
	pub shape: Shape,
	/// 形の位置と大きさの基準。
	pub area: ShapeBox,
}

/// 切り抜く形。長さは基準の範囲から求める。
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
	/// 基準の範囲そのもの。角の丸みにも従う。
	Whole,
	/// 上、右、下、左の辺から内側への長さと、左上から時計回りの角の半径。
	Inset {
		sides: [Length; 4],
		radii: [[Length; 2]; 4],
	},
	Circle {
		radius: ShapeRadius,
		at: [Length; 2],
	},
	Ellipse {
		radii: [ShapeRadius; 2],
		at: [Length; 2],
	},
	Polygon {
		rule: FillRule,
		points: Vec<[Length; 2]>,
	},
	/// SVG のパス。座標は px。
	Path {
		rule: FillRule,
		path: Arc<VectorPath>,
	},
}

/// 円とだ円の半径。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShapeRadius {
	Length(Length),
	/// 中心から近い辺まで。
	Closest,
	/// 中心から遠い辺まで。
	Farthest,
}

/// 形の基準にする範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeBox {
	Margin,
	Border,
	Padding,
	Content,
}

/// 範囲の名前。SVG だけの名前は、CSS の仕様で決まっている範囲に置き換える。
const BOXES: &[(&str, ShapeBox)] = &[
	("margin-box", ShapeBox::Margin),
	("border-box", ShapeBox::Border),
	("padding-box", ShapeBox::Padding),
	("content-box", ShapeBox::Content),
	("fill-box", ShapeBox::Content),
	("stroke-box", ShapeBox::Border),
	("view-box", ShapeBox::Border),
];
const RULES: &[(&str, FillRule)] = &[
	("nonzero", FillRule::NonZero),
	("evenodd", FillRule::EvenOdd),
];

/// `none`、形、基準の範囲を読む。形と範囲は、どちらを先に書いてもよい。
pub(super) fn clip_path(value: &[Tok], cx: &Context<'_>) -> Option<Option<ClipPath>> {
	let area = |token: &Tok| keyword(std::slice::from_ref(token), BOXES);
	let (shape, area) = match value {
		[one] if one.is("none") => return Some(None),
		[one] => match area(one) {
			Some(area) => (Shape::Whole, area),
			None => (shape(one, cx)?, ShapeBox::Border),
		},
		[first, second] => match area(first) {
			Some(area) => (shape(second, cx)?, area),
			None => (shape(first, cx)?, area(second)?),
		},
		_ => return None,
	};

	Some(Some(ClipPath { shape, area }))
}

/// 形の関数を1つ読む。
fn shape(token: &Tok, cx: &Context<'_>) -> Option<Shape> {
	let Tok::Func(name, args) = token else {
		return None;
	};

	match &**name {
		"inset" => inset(args, cx),
		"circle" => {
			let (size, at) = round_shape(args, cx)?;
			let radius = match size {
				[] => ShapeRadius::Closest,
				[one] => radius(one, cx)?,
				_ => return None,
			};

			Some(Shape::Circle { radius, at })
		}
		"ellipse" => {
			let (size, at) = round_shape(args, cx)?;
			let radii = match size {
				[] => [ShapeRadius::Closest; 2],
				[across, down] => [radius(across, cx)?, radius(down, cx)?],
				_ => return None,
			};

			Some(Shape::Ellipse { radii, at })
		}
		"polygon" => {
			let (rule, rest) = fill_rule(args)?;
			let points = rest
				.split(|token| *token == Tok::Comma)
				.map(|point| match point {
					[x, y] => Some([cx.units.length(x)?, cx.units.length(y)?]),
					_ => None,
				})
				.collect::<Option<_>>()?;

			Some(Shape::Polygon { rule, points })
		}
		"path" => {
			let (rule, rest) = fill_rule(args)?;
			let Some(Tok::Str(text)) = single(rest) else {
				return None;
			};
			let path = Arc::new(vector::parse(text).ok()?);

			Some(Shape::Path { rule, path })
		}
		_ => None,
	}
}

/// 先頭に書ける重なりの規則と、その後の値に分ける。
fn fill_rule(args: &[Tok]) -> Option<(FillRule, &[Tok])> {
	let rule = args
		.first()
		.and_then(|token| keyword(std::slice::from_ref(token), RULES));

	match rule {
		Some(rule) => match &args[1..] {
			[Tok::Comma, rest @ ..] => Some((rule, rest)),
			_ => None,
		},
		None => Some((FillRule::NonZero, args)),
	}
}

/// `inset(上 右 下 左 round 半径)` を読む。
fn inset(args: &[Tok], cx: &Context<'_>) -> Option<Shape> {
	let round = args.iter().position(|token| token.is("round"));
	let sides = four(&args[..round.unwrap_or(args.len())], |token| {
		cx.units.length(token)
	})?;
	let radii = match round {
		Some(at) => super::apply_paint::corners(&args[at + 1..], cx)?,
		None => Default::default(),
	};

	Some(Shape::Inset { sides, radii })
}

/// `circle()` と `ellipse()` の中身を、半径の並びと中心に分ける。
fn round_shape<'a>(args: &'a [Tok], cx: &Context<'_>) -> Option<(&'a [Tok], [Length; 2])> {
	match args.iter().position(|token| token.is("at")) {
		Some(index) => Some((&args[..index], position(&args[index + 1..], cx)?)),
		None => Some((args, [Length::percent(0.5); 2])),
	}
}

/// 半径を1つ読む。
fn radius(token: &Tok, cx: &Context<'_>) -> Option<ShapeRadius> {
	match token.ident() {
		Some("closest-side") => Some(ShapeRadius::Closest),
		Some("farthest-side") => Some(ShapeRadius::Farthest),
		_ => cx.positive(token).map(ShapeRadius::Length),
	}
}
