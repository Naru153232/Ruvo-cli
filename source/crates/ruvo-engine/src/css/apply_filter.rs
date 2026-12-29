//! `filter` と `backdrop-filter` の値を読む。

use ruvo_platform::{Color, Filter};

use super::apply::{Context, color, single};
use super::style::Style;
use super::token::Tok;
use super::value::angle;

/// `none` か、効果の関数の並びを読む。
pub(super) fn filters(style: &Style, value: &[Tok], cx: &Context<'_>) -> Option<Vec<Filter>> {
	if let [token] = value
		&& token.is("none")
	{
		return Some(Vec::new());
	}

	if value.is_empty() {
		return None;
	}

	value
		.iter()
		.map(|token| function(style, token, cx))
		.collect()
}

/// 1つの関数を読む。
fn function(style: &Style, token: &Tok, cx: &Context<'_>) -> Option<Filter> {
	let Tok::Func(name, args) = token else {
		return None;
	};

	match &**name {
		"blur" => {
			let sigma = match args.as_slice() {
				[] => 0.0,
				args => cx.positive(single(args)?)?.resolve(0.0),
			};

			Some(Filter::Blur(sigma))
		}
		"drop-shadow" => drop_shadow(style, args, cx),
		"hue-rotate" => {
			let turn = match args.as_slice() {
				[] => 0.0,
				args => angle(single(args)?)?,
			};

			Some(Filter::Matrix(hue_rotate(turn)))
		}
		name => {
			let amount = match args.as_slice() {
				[] => 1.0,
				[Tok::Percent(value)] => *value,
				args => cx.units.number(single(args)?)?,
			}
			.max(0.0);
			let partial = amount.min(1.0);

			let matrix = match name {
				"brightness" => linear(amount, 0.0),
				"contrast" => linear(amount, 0.5 - 0.5 * amount),
				"invert" => linear(1.0 - 2.0 * partial, partial),
				"opacity" => opacity(partial),
				"grayscale" => saturate(1.0 - partial, [0.2126, 0.7152, 0.0722]),
				"saturate" => saturate(amount, [0.213, 0.715, 0.072]),
				"sepia" => sepia(partial),
				_ => return None,
			};

			Some(Filter::Matrix(matrix))
		}
	}
}

/// `drop-shadow(x y blur? color?)` を読む。色を省くと文字の色を使う。
fn drop_shadow(style: &Style, args: &[Tok], cx: &Context<'_>) -> Option<Filter> {
	let mut lengths = Vec::new();
	let mut shade: Option<Color> = None;

	for token in args {
		match color(style, token) {
			Some(value) => shade = Some(value),
			None => lengths.push(cx.auto_length(token)??.resolve(0.0)),
		}
	}

	let (x, y, blur) = match lengths[..] {
		[x, y] => (x, y, 0.0),
		[x, y, blur] => (x, y, blur.max(0.0)),
		_ => return None,
	};

	Some(Filter::DropShadow {
		x,
		y,
		blur,
		color: shade.unwrap_or_else(|| style.color()),
	})
}

/// R、G、B それぞれに同じ倍率と加える値を使う行列。
fn linear(slope: f32, add: f32) -> [f32; 20] {
	let mut out = [0.0; 20];

	for row in 0..3 {
		out[row * 5 + row] = slope;
		out[row * 5 + 4] = add;
	}

	out[18] = 1.0;
	out
}

/// アルファだけを倍にする行列。
fn opacity(amount: f32) -> [f32; 20] {
	let mut out = linear(1.0, 0.0);

	out[18] = amount;
	out
}

/// RGB の3行3列から行列を作る。
fn from_rgb(rows: [[f32; 3]; 3]) -> [f32; 20] {
	let mut out = linear(0.0, 0.0);

	for (row, values) in rows.iter().enumerate() {
		out[row * 5..row * 5 + 3].copy_from_slice(values);
	}

	out
}

/// 鮮やかさを `amount` 倍にする。0 で明るさだけになる。
fn saturate(amount: f32, luma: [f32; 3]) -> [f32; 20] {
	from_rgb(std::array::from_fn(|row| {
		std::array::from_fn(|column| {
			let own = if row == column { amount } else { 0.0 };

			own + luma[column] * (1.0 - amount)
		})
	}))
}

/// セピア調に `amount` だけ近づける。
fn sepia(amount: f32) -> [f32; 20] {
	const FULL: [[f32; 3]; 3] = [
		[0.393, 0.769, 0.189],
		[0.349, 0.686, 0.168],
		[0.272, 0.534, 0.131],
	];

	from_rgb(std::array::from_fn(|row| {
		std::array::from_fn(|column| {
			let own = if row == column { 1.0 } else { 0.0 };

			own + (FULL[row][column] - own) * amount
		})
	}))
}

/// 色相を回す。
fn hue_rotate(radians: f32) -> [f32; 20] {
	let (sin, cos) = radians.sin_cos();

	const LUMA: [f32; 3] = [0.213, 0.715, 0.072];
	const SIN: [[f32; 3]; 3] = [
		[-0.213, -0.715, 0.928],
		[0.143, 0.140, -0.283],
		[-0.787, 0.715, 0.072],
	];

	from_rgb(std::array::from_fn(|row| {
		std::array::from_fn(|column| {
			let own = if row == column { 1.0 } else { 0.0 };

			LUMA[column] + cos * (own - LUMA[column]) + sin * SIN[row][column]
		})
	}))
}
