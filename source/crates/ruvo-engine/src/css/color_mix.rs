//! `color-mix()`、`color()`、`light-dark()`、相対色(`rgb(from …)` など)を読む。
//!
//! 計算は途中で sRGB の範囲に収めず、最後の結果だけを成分ごとに端へ寄せる。
//! 明示した `none` は、ほかの色の書き方と同じく0とみなす。

use ruvo_platform::{Color, ColorScheme, Size, Viewport};

use super::color_space::{self, encode, to_oklab};
use super::token::Tok;
use super::value::{self, Units, angle};

/// 3行3列の行列。
type Matrix = [[f32; 3]; 3];

const SRGB_TO_XYZ: Matrix = [
	[0.412_390_8, 0.357_584_33, 0.180_480_8],
	[0.212_639, 0.715_168_65, 0.072_192_32],
	[0.019_330_818, 0.119_194_78, 0.950_532_14],
];
const XYZ_TO_SRGB: Matrix = [
	[3.240_97, -1.537_383_2, -0.498_610_76],
	[-0.969_243_65, 1.875_967_5, 0.041_555_06],
	[0.055_630_08, -0.203_976_96, 1.056_971_5],
];
const P3_TO_XYZ: Matrix = [
	[0.486_570_95, 0.265_667_7, 0.198_217_28],
	[0.228_974_56, 0.691_738_5, 0.079_286_91],
	[0.0, 0.045_113_38, 1.043_944_4],
];
const XYZ_TO_P3: Matrix = [
	[2.493_497, -0.931_383_6, -0.402_710_8],
	[-0.829_489, 1.762_664, 0.023_624_685],
	[0.035_845_83, -0.076_172_39, 0.956_884_5],
];
const A98_TO_XYZ: Matrix = [
	[0.576_669, 0.185_558_24, 0.188_228_64],
	[0.297_344_98, 0.627_363_56, 0.075_291_46],
	[0.027_031_36, 0.070_688_85, 0.991_337_54],
];
const XYZ_TO_A98: Matrix = [
	[2.041_588, -0.565_007, -0.344_731_36],
	[-0.969_243_65, 1.875_967_5, 0.041_555_06],
	[0.013_444_28, -0.118_362_39, 1.015_175],
];
/// ProPhoto の行列は、白の基準が D50。
const PROPHOTO_TO_XYZ: Matrix = [
	[0.797_766_6, 0.135_181_3, 0.031_347_73],
	[0.288_074_82, 0.711_835_24, 0.000_089_936_94],
	[0.0, 0.0, 0.825_104_6],
];
const XYZ_TO_PROPHOTO: Matrix = [
	[1.345_786_9, -0.255_572_1, -0.051_101_865],
	[-0.544_630_7, 1.508_247_7, 0.020_527_447],
	[0.0, 0.0, 1.211_967_5],
];
const REC2020_TO_XYZ: Matrix = [
	[0.636_958, 0.144_616_9, 0.168_880_97],
	[0.262_700_2, 0.677_998_07, 0.059_301_715],
	[0.0, 0.028_072_694, 1.060_985],
];
const XYZ_TO_REC2020: Matrix = [
	[1.716_651_2, -0.355_670_78, -0.253_366_3],
	[-0.666_684_35, 1.616_481_2, 0.015_768_546],
	[0.017_639_857, -0.042_770_613, 0.942_103_1],
];
const D65_TO_D50: Matrix = [
	[1.047_929_8, 0.022_946_87, -0.050_192_23],
	[0.029_627_81, 0.990_434_45, -0.017_073_8],
	[-0.009_243_04, 0.015_055_19, 0.751_874_3],
];
const D50_TO_D65: Matrix = [
	[0.955_473_4, -0.023_098_45, 0.063_259_32],
	[-0.028_369_71, 1.009_995_4, 0.021_041_44],
	[0.012_314_01, -0.020_507_65, 1.330_365_9],
];
const REC2020_ALPHA: f32 = 1.099_296_8;
const REC2020_BETA: f32 = 0.018_053_97;

/// 色を混ぜる座標。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Space {
	Srgb,
	Linear,
	P3,
	A98,
	ProPhoto,
	Rec2020,
	Xyz,
	XyzD50,
	Lab,
	Oklab,
	Lch,
	Oklch,
	Hsl,
	Hwb,
}

impl Space {
	/// CSS の名前から座標を探す。
	fn parse(name: &str) -> Option<Self> {
		Some(match &*name.to_ascii_lowercase() {
			"srgb" => Self::Srgb,
			"srgb-linear" => Self::Linear,
			"display-p3" => Self::P3,
			"a98-rgb" => Self::A98,
			"prophoto-rgb" => Self::ProPhoto,
			"rec2020" => Self::Rec2020,
			"xyz" | "xyz-d65" => Self::Xyz,
			"xyz-d50" => Self::XyzD50,
			"lab" => Self::Lab,
			"oklab" => Self::Oklab,
			"lch" => Self::Lch,
			"oklch" => Self::Oklch,
			"hsl" => Self::Hsl,
			"hwb" => Self::Hwb,
			_ => return None,
		})
	}

	/// 色相を持つ座標なら、その位置を返す。
	fn hue_at(self) -> Option<usize> {
		match self {
			Self::Hsl | Self::Hwb => Some(0),
			Self::Lch | Self::Oklch => Some(2),
			_ => None,
		}
	}

	/// `color()` で使える座標かを返す。
	fn is_predefined(self) -> bool {
		!matches!(
			self,
			Self::Lab | Self::Oklab | Self::Lch | Self::Oklch | Self::Hsl | Self::Hwb
		)
	}
}

/// 色相の回り方。
#[derive(Debug, Clone, Copy)]
enum Hue {
	Shorter,
	Longer,
	Increasing,
	Decreasing,
}

/// このファイルが扱う色の関数を読み、sRGB の範囲に収める。
pub(super) fn color(name: &str, args: &[Tok], current: Color) -> Option<Color> {
	let found = match name {
		"color-mix" => mix(args, current)?,
		"color" => predefined(args)?,
		// 読めるかの確認と、配色がわからない場所では、明るい側にする。
		"light-dark" => {
			let [light, dark] = pair(args)?;

			value::color(dark, current)?;
			value::color(light, current)?
		}
		_ => return None,
	};
	let in_range = |part: f32| part.clamp(0.0, 1.0);

	Some(Color::rgba(
		in_range(found.r),
		in_range(found.g),
		in_range(found.b),
		in_range(found.a),
	))
}

/// `light-dark()` の2つの引数を返す。
fn pair(args: &[Tok]) -> Option<[&Tok; 2]> {
	match args {
		[light, Tok::Comma, dark] => Some([light, dark]),
		_ => None,
	}
}

/// 値の中の `light-dark()` を、OS の配色の側に置き換える。含まなければ `None`。
pub(crate) fn scheme_value(value: &[Tok], scheme: ColorScheme) -> Option<Vec<Tok>> {
	if !value.iter().any(has_light_dark) {
		return None;
	}

	let choose = |token: &Tok| match token {
		Tok::Func(name, args) if &**name == "light-dark" => {
			let chosen = pair(args).map(|[light, dark]| match scheme {
				ColorScheme::Dark => dark,
				_ => light,
			});

			match chosen {
				Some(chosen) => scheme_value(std::slice::from_ref(chosen), scheme)
					.and_then(|mut found| found.pop())
					.unwrap_or_else(|| chosen.clone()),
				None => token.clone(),
			}
		}
		Tok::Func(name, args) => Tok::Func(
			name.clone(),
			scheme_value(args, scheme).unwrap_or_else(|| args.clone()),
		),
		other => other.clone(),
	};

	Some(value.iter().map(choose).collect())
}

/// 字句か、その中に `light-dark()` があるかを返す。
fn has_light_dark(token: &Tok) -> bool {
	match token {
		Tok::Func(name, args) => &**name == "light-dark" || args.iter().any(has_light_dark),
		_ => false,
	}
}

/// sRGB の範囲に収める前の色を読む。
fn wide(token: &Tok, current: Color) -> Option<Color> {
	if let Some(color) = color_space::oklab_mixed(token) {
		return Some(color);
	}

	match token {
		Tok::Func(name, args) if &**name == "color-mix" => mix(args, current),
		Tok::Func(name, args)
			if &**name == "color" && !args.first().is_some_and(|t| t.is("from")) =>
		{
			predefined(args)
		}
		_ => value::color(token, current),
	}
}

/// `color(display-p3 1 0 0 / 50%)` を読む。
fn predefined(args: &[Tok]) -> Option<Color> {
	let space = Space::parse(args.first()?.ident()?).filter(|space| space.is_predefined())?;
	let part = |token: &Tok| match token {
		Tok::Number(value) | Tok::Percent(value) => Some(*value),
		token if token.is("none") => Some(0.0),
		_ => None,
	};
	let (channels, alpha) = match &args[1..] {
		[a, b, c] => ([a, b, c], 1.0),
		[a, b, c, Tok::Delim('/'), alpha] => ([a, b, c], part(alpha)?.clamp(0.0, 1.0)),
		_ => return None,
	};
	let values = [part(channels[0])?, part(channels[1])?, part(channels[2])?];
	let [r, g, b] = to_srgb(space, values);

	Some(Color::rgba(r, g, b, alpha))
}

/// `color-mix(in 座標 [回り方 hue], 色 割合, 色 割合)` を読む。
fn mix(args: &[Tok], current: Color) -> Option<Color> {
	let mut parts: Vec<&[Tok]> = args.split(|token| *token == Tok::Comma).collect();
	let mut space = Space::Oklab;
	let mut hue = Hue::Shorter;

	if let [first, rest @ ..] = parts.first().copied()?
		&& first.is("in")
	{
		space = Space::parse(rest.first()?.ident()?)?;
		hue = match &rest[1..] {
			[] => Hue::Shorter,
			[method, word] if word.is("hue") && space.hue_at().is_some() => {
				match method.ident()? {
					"shorter" => Hue::Shorter,
					"longer" => Hue::Longer,
					"increasing" => Hue::Increasing,
					"decreasing" => Hue::Decreasing,
					_ => return None,
				}
			}
			_ => return None,
		};
		parts.remove(0);
	}

	let [first, second] = parts[..] else {
		return None;
	};
	let (from, p1) = stop(first, current)?;
	let (to, p2) = stop(second, current)?;
	let (p1, p2) = match (p1, p2) {
		(Some(p1), Some(p2)) => (p1, p2),
		(Some(p1), None) => (p1, 1.0 - p1),
		(None, Some(p2)) => (1.0 - p2, p2),
		(None, None) => (0.5, 0.5),
	};
	let sum = p1 + p2;

	if sum <= 0.0 {
		return None;
	}

	let t = p2 / sum;
	let mut a = from_srgb(space, from);
	let mut b = from_srgb(space, to);
	let alpha = from.a + (to.a - from.a) * t;

	if let Some(at) = space.hue_at() {
		// 色味のない色の色相は、もう一方の色から取る。
		if a[at].is_nan() {
			a[at] = if b[at].is_nan() { 0.0 } else { b[at] };
		}

		if b[at].is_nan() {
			b[at] = a[at];
		}
	}

	let mut out = [0.0; 3];

	for (index, value) in out.iter_mut().enumerate() {
		*value = if space.hue_at() == Some(index) {
			mix_hue(a[index], b[index], t, hue)
		} else {
			// 不透明度を掛けてから混ぜる。
			let mixed = a[index] * from.a * (1.0 - t) + b[index] * to.a * t;

			if alpha > 0.0 {
				mixed / alpha
			} else {
				a[index] + (b[index] - a[index]) * t
			}
		};
	}

	let [r, g, blue] = to_srgb(space, out);

	Some(Color::rgba(r, g, blue, alpha * sum.min(1.0)))
}

/// `色 割合` か `割合 色` を読む。
fn stop(tokens: &[Tok], current: Color) -> Option<(Color, Option<f32>)> {
	let (color, percent) = match tokens {
		[color] => (color, None),
		[Tok::Percent(percent), color] | [color, Tok::Percent(percent)] => (color, Some(*percent)),
		_ => return None,
	};

	if percent.is_some_and(|percent| !(0.0..=1.0).contains(&percent)) {
		return None;
	}

	Some((wide(color, current)?, percent))
}

/// 色相(度)を、指定の回り方で混ぜる。
fn mix_hue(from: f32, to: f32, t: f32, method: Hue) -> f32 {
	let from = from.rem_euclid(360.0);
	let mut difference = to.rem_euclid(360.0) - from;

	match method {
		Hue::Shorter if difference > 180.0 => difference -= 360.0,
		Hue::Shorter if difference < -180.0 => difference += 360.0,
		Hue::Longer if difference > 0.0 && difference < 180.0 => difference -= 360.0,
		Hue::Longer if difference > -180.0 && difference <= 0.0 => difference += 360.0,
		Hue::Increasing if difference < 0.0 => difference += 360.0,
		Hue::Decreasing if difference > 0.0 => difference -= 360.0,
		_ => {}
	}

	(from + difference * t).rem_euclid(360.0)
}

/// 行列を掛ける。
fn apply(matrix: &Matrix, value: [f32; 3]) -> [f32; 3] {
	matrix.map(|row| row[0] * value[0] + row[1] * value[1] + row[2] * value[2])
}

/// sRGB の値を、光の強さに比例する値に直す。
fn decode(value: f32) -> f32 {
	match value <= 0.040_45 {
		true => value / 12.92,
		false => ((value + 0.055) / 1.055).powf(2.4),
	}
}

/// 指定の座標の値を sRGB に直す。
fn to_srgb(space: Space, value: [f32; 3]) -> [f32; 3] {
	let signed = |v: f32, power: f32| v.abs().powf(power).copysign(v);
	let from_xyz = |xyz| apply(&XYZ_TO_SRGB, xyz).map(encode);
	let [a, b, c] = value;
	let polar = |chroma: f32, hue: f32| {
		let (sin, cos) = hue.to_radians().sin_cos();

		[chroma * cos, chroma * sin]
	};

	match space {
		Space::Srgb => value,
		Space::Linear => value.map(encode),
		Space::Xyz => from_xyz(value),
		Space::XyzD50 => from_xyz(apply(&D50_TO_D65, value)),
		Space::P3 => from_xyz(apply(&P3_TO_XYZ, value.map(decode))),
		Space::A98 => from_xyz(apply(&A98_TO_XYZ, value.map(|v| signed(v, 563.0 / 256.0)))),
		Space::ProPhoto => {
			let linear = value.map(|v| match v.abs() <= 16.0 / 512.0 {
				true => v / 16.0,
				false => signed(v, 1.8),
			});

			from_xyz(apply(&D50_TO_D65, apply(&PROPHOTO_TO_XYZ, linear)))
		}
		Space::Rec2020 => {
			let linear = value.map(|v| match v.abs() < REC2020_BETA * 4.5 {
				true => v / 4.5,
				false => ((v.abs() + REC2020_ALPHA - 1.0) / REC2020_ALPHA)
					.powf(1.0 / 0.45)
					.copysign(v),
			});

			from_xyz(apply(&REC2020_TO_XYZ, linear))
		}
		Space::Lab => color_space::lab(a, b, c),
		Space::Oklab => color_space::oklab(a, b, c),
		Space::Lch => {
			let [x, y] = polar(b.max(0.0), c);

			color_space::lab(a, x, y)
		}
		Space::Oklch => {
			let [x, y] = polar(b.max(0.0), c);

			color_space::oklab(a, x, y)
		}
		Space::Hsl => value::hsl_to_rgb(a, b / 100.0, c / 100.0),
		Space::Hwb => color_space::hwb(a, b, c),
	}
}

/// sRGB の色を指定の座標に直す。色味がなく決まらない色相は NaN にする。
fn from_srgb(space: Space, color: Color) -> [f32; 3] {
	let signed = |v: f32, power: f32| v.abs().powf(power).copysign(v);
	let srgb = [color.r, color.g, color.b];
	let xyz = apply(&SRGB_TO_XYZ, srgb.map(decode));
	let d50 = apply(&D65_TO_D50, xyz);
	let polar = |[l, a, b]: [f32; 3], least: f32| {
		let chroma = a.hypot(b);
		let hue = match chroma < least {
			true => f32::NAN,
			false => b.atan2(a).to_degrees().rem_euclid(360.0),
		};

		[l, chroma, hue]
	};
	let oklab = || {
		let lab = to_oklab(color);

		[lab.r, lab.g, lab.b]
	};

	match space {
		Space::Srgb => srgb,
		Space::Linear => srgb.map(decode),
		Space::Xyz => xyz,
		Space::XyzD50 => d50,
		Space::P3 => apply(&XYZ_TO_P3, xyz).map(encode),
		Space::A98 => apply(&XYZ_TO_A98, xyz).map(|v| signed(v, 256.0 / 563.0)),
		Space::ProPhoto => apply(&XYZ_TO_PROPHOTO, d50).map(|v| match v.abs() < 1.0 / 512.0 {
			true => v * 16.0,
			false => signed(v, 1.0 / 1.8),
		}),
		Space::Rec2020 => apply(&XYZ_TO_REC2020, xyz).map(|v| match v.abs() < REC2020_BETA {
			true => v * 4.5,
			false => (REC2020_ALPHA * v.abs().powf(0.45) - (REC2020_ALPHA - 1.0)).copysign(v),
		}),
		Space::Lab => to_lab(d50),
		Space::Oklab => oklab(),
		Space::Lch => polar(to_lab(d50), 0.02),
		Space::Oklch => polar(oklab(), 0.000_2),
		Space::Hsl | Space::Hwb => {
			let [r, g, b] = srgb;
			let max = r.max(g).max(b);
			let min = r.min(g).min(b);
			let delta = max - min;
			let hue = if delta < 1e-5 {
				f32::NAN
			} else if max == r {
				60.0 * ((g - b) / delta).rem_euclid(6.0)
			} else if max == g {
				60.0 * ((b - r) / delta + 2.0)
			} else {
				60.0 * ((r - g) / delta + 4.0)
			};

			if space == Space::Hwb {
				return [hue, min * 100.0, (1.0 - max) * 100.0];
			}

			let lightness = (max + min) / 2.0;
			let range = 1.0 - (2.0 * lightness - 1.0).abs();
			let saturation = if range < 1e-5 { 0.0 } else { delta / range };

			[hue, saturation * 100.0, lightness * 100.0]
		}
	}
}

/// D50 の XYZ を CIE Lab にする。
fn to_lab(xyz: [f32; 3]) -> [f32; 3] {
	const WHITE: [f32; 3] = [0.964_295_7, 1.0, 0.825_104_6];
	const EPSILON: f32 = 216.0 / 24389.0;
	const KAPPA: f32 = 24389.0 / 27.0;

	let curve = |v: f32| match v > EPSILON {
		true => v.cbrt(),
		false => (KAPPA * v + 16.0) / 116.0,
	};
	let [x, y, z] = [0, 1, 2].map(|index: usize| curve(xyz[index] / WHITE[index]));

	[116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// `rgb(from 色 r g b)` などを、座標の値を当てはめた普通の書き方にする。
pub(super) fn relative(name: &str, args: &[Tok], current: Color) -> Option<Color> {
	let [from, origin, rest @ ..] = args else {
		return None;
	};

	if !from.is("from") {
		return None;
	}

	let origin = wide(origin, current)?;
	let (space, prefix, names, rest) = match name {
		"rgb" | "rgba" => (Space::Srgb, None, ["r", "g", "b"], rest),
		"hsl" | "hsla" => (Space::Hsl, None, ["h", "s", "l"], rest),
		"hwb" => (Space::Hwb, None, ["h", "w", "b"], rest),
		"lab" => (Space::Lab, None, ["l", "a", "b"], rest),
		"oklab" => (Space::Oklab, None, ["l", "a", "b"], rest),
		"lch" => (Space::Lch, None, ["l", "c", "h"], rest),
		"oklch" => (Space::Oklch, None, ["l", "c", "h"], rest),
		"color" => {
			let (first, rest) = rest.split_first()?;
			let space = Space::parse(first.ident()?).filter(|space| space.is_predefined())?;
			let names = match space {
				Space::Xyz | Space::XyzD50 => ["x", "y", "z"],
				_ => ["r", "g", "b"],
			};

			(space, Some(first), names, rest)
		}
		_ => return None,
	};
	let mut values = from_srgb(space, origin).map(|v| if v.is_nan() { 0.0 } else { v });

	if matches!(name, "rgb" | "rgba") {
		values = values.map(|v| v * 255.0);
	}

	let known = [
		(names[0], values[0]),
		(names[1], values[1]),
		(names[2], values[2]),
		("alpha", origin.a),
	];
	let mut out: Vec<Tok> = prefix.into_iter().cloned().collect();

	for token in rest {
		out.push(match substitute(token, &known) {
			Tok::Func(function, inner) => Tok::Number(number(&Tok::Func(function, inner))?),
			Tok::Dim(value, unit) => Tok::Number(angle(&Tok::Dim(value, unit))?.to_degrees()),
			other => other,
		});
	}

	if !rest.contains(&Tok::Delim('/')) {
		out.extend([Tok::Delim('/'), Tok::Number(origin.a)]);
	}

	let name = match name {
		"rgba" => "rgb",
		"hsla" => "hsl",
		other => other,
	};

	value::color(&Tok::Func(name.into(), out), current)
}

/// 座標の名前を、元の色の値に置き換える。
fn substitute(token: &Tok, known: &[(&str, f32)]) -> Tok {
	match token {
		Tok::Ident(word) => known
			.iter()
			.find(|(name, _)| word.eq_ignore_ascii_case(name))
			.map_or_else(|| token.clone(), |(_, value)| Tok::Number(*value)),
		Tok::Func(name, args) => Tok::Func(
			name.clone(),
			args.iter().map(|arg| substitute(arg, known)).collect(),
		),
		other => other.clone(),
	}
}

/// 単位のない数だけの `calc()` などを計算する。
fn number(token: &Tok) -> Option<f32> {
	let viewport = Viewport::new(0.0, 0.0, 1.0);
	let units = Units {
		font_size: 16.0,
		root_font_size: 16.0,
		line_height: 19.2,
		root_line_height: 19.2,
		viewport: &viewport,
		query: Size::default(),
	};

	units.number(token)
}
