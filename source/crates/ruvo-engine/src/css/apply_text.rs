//! 文字と、子に継承するプロパティ。

use ruvo_platform::{Color, Cursor, LineShape, TabSize, TextAlign};

use super::apply::{Applied, Context, color, keyword, single};
use super::apply_paint::line_style;
use super::length::Length;
use super::style::{Line, LineKind, Shadow, Style, TextLine, TextShade, UserSelect, WhiteSpace};
use super::token::Tok;
use crate::text_transform::{Case, TextTransform};

const SIZES: &[(&str, f32)] = &[
	("xx-small", 9.0),
	("x-small", 10.0),
	("small", 13.0),
	("medium", 16.0),
	("large", 18.0),
	("x-large", 24.0),
	("xx-large", 32.0),
];
const ALIGN: &[(&str, TextAlign)] = &[
	("start", TextAlign::Start),
	("left", TextAlign::Start),
	("center", TextAlign::Center),
	("end", TextAlign::End),
	("right", TextAlign::End),
	("justify", TextAlign::Justify),
];
/// 線を引く場所。順は [`TextLine::places`] と同じ。
const LINE_PLACE: [&str; 3] = ["underline", "overline", "line-through"];
const LINE_SHAPE: &[(&str, LineShape)] = &[
	("solid", LineShape::Solid),
	("double", LineShape::Double),
	("dotted", LineShape::Dotted),
	("dashed", LineShape::Dashed),
	("wavy", LineShape::Wavy),
];
const WHITE_SPACE: &[(&str, WhiteSpace)] = &[
	("normal", WhiteSpace::Normal),
	("nowrap", WhiteSpace::NoWrap),
	("pre", WhiteSpace::Pre),
	("pre-wrap", WhiteSpace::PreWrap),
	("pre-line", WhiteSpace::PreLine),
];
const CURSOR: &[(&str, Option<Cursor>)] = &[
	("auto", None),
	("default", Some(Cursor::Default)),
	("pointer", Some(Cursor::Pointer)),
	("text", Some(Cursor::Text)),
	("grab", Some(Cursor::Grab)),
	("grabbing", Some(Cursor::Grabbing)),
	("not-allowed", Some(Cursor::NotAllowed)),
	("move", Some(Cursor::Move)),
	("crosshair", Some(Cursor::Crosshair)),
	("wait", Some(Cursor::Wait)),
	("col-resize", Some(Cursor::ColResize)),
	("row-resize", Some(Cursor::RowResize)),
	("none", Some(Cursor::None)),
];

/// このファイルが扱うプロパティなら反映する。
pub fn apply(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	font(style, name, value, cx)
		.or_else(|| decoration(style, name, value, cx))
		.or_else(|| paragraph(style, name, value, cx))
}

/// 文字に引く線のプロパティ。
fn decoration(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let line = &mut style.paint.text_line;
	let done = match name {
		"text-decoration" => decoration_shorthand(style, value, cx),
		"text-decoration-line" => line_places(value).map(|places| line.places = places),
		"text-decoration-style" => keyword(value, LINE_SHAPE).map(|shape| line.shape = shape),
		"text-decoration-color" => single(value)
			.and_then(|token| line_color(style, token))
			.map(|color| style.paint.text_line.color = color),
		"text-decoration-thickness" => single(value)
			.and_then(|token| line_length(token, &["auto", "from-font"], cx))
			.map(|thickness| line.thickness = thickness),
		"text-underline-offset" => single(value)
			.and_then(|token| line_length(token, &["auto"], cx))
			.map(|offset| style.text.underline_offset = offset),
		_ => return None,
	};

	style.update_decorations();
	Some(done.into())
}

/// 線を引く場所を、下、上、中央の順に読む。
fn line_places(value: &[Tok]) -> Option<[bool; 3]> {
	let mut places = [false; 3];

	if matches!(value, [token] if token.is("none")) {
		return Some(places);
	}

	for token in value {
		let place = LINE_PLACE.iter().position(|name| token.is(name))?;

		// 同じ場所は、1度しか書けない。
		if std::mem::replace(&mut places[place], true) {
			return None;
		}
	}

	(!value.is_empty()).then_some(places)
}

/// 線の色を読む。文字の色のままなら `None` にし、後で変わった文字の色にも従わせる。
fn line_color(style: &Style, token: &Tok) -> Option<Option<Color>> {
	match token.is("currentcolor") {
		true => Some(None),
		false => color(style, token).map(Some),
	}
}

/// 線の太さか位置を読む。`auto` にあたる語は `None` にする。
fn line_length(token: &Tok, automatic: &[&str], cx: &Context<'_>) -> Option<Option<Length>> {
	match automatic.iter().any(|name| token.is(name)) {
		true => Some(None),
		false => cx.units.length(token).map(Some),
	}
}

/// `text-decoration: underline wavy red 2px` を読む。書かれていない値は初期値に戻す。
fn decoration_shorthand(style: &mut Style, value: &[Tok], cx: &Context<'_>) -> Option<()> {
	let mut line = TextLine {
		inherited: style.paint.text_line.inherited,
		..TextLine::default()
	};
	let is_place =
		|token: &&Tok| token.is("none") || (LINE_PLACE.iter()).any(|name| token.is(name));
	let places: Vec<Tok> = value.iter().filter(is_place).cloned().collect();

	if !places.is_empty() {
		line.places = line_places(&places)?;
	}

	for token in value.iter().filter(|token| !is_place(token)) {
		if let Some(shape) = keyword(std::slice::from_ref(token), LINE_SHAPE) {
			line.shape = shape;
		} else if let Some(color) = line_color(style, token) {
			line.color = color;
		} else {
			line.thickness = line_length(token, &["auto", "from-font"], cx)?;
		}
	}

	style.paint.text_line = line;
	(!value.is_empty()).then_some(())
}

/// 字形と色のプロパティ。
fn font(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let parent = &cx.parent.text.font;
	let done = match name {
		"color" => single(value)
			// 文字の色での `currentColor` は親の色を指す。
			.and_then(|token| {
				let color = super::value::color(token, parent.color)?;

				Some((color, super::apply_paint::is_wide(cx.parent, token)))
			})
			.map(|(color, wide)| {
				(style.text.font.color, style.text.wide_color) = (color, wide);
			}),
		"font-size" => single(value)
			.and_then(|token| font_size(token, cx))
			.map(|size| style.text.font.size = size),
		"font-weight" => single(value)
			.and_then(|token| font_weight(token, parent.weight))
			.map(|weight| style.text.font.weight = weight),
		"font-variant-numeric" => keyword(value, &[("normal", false), ("tabular-nums", true)])
			.map(|enabled| style.text.font.tabular_nums = enabled),
		"font-style" => keyword(
			value,
			&[("normal", false), ("italic", true), ("oblique", true)],
		)
		.map(|italic| style.text.font.italic = italic),
		"font-family" => family(value).map(|family| style.text.font.family = family.into()),
		"letter-spacing" => single(value)
			.and_then(|token| match token.is("normal") {
				true => Some(0.0),
				false => cx.units.pixels(token),
			})
			.map(|spacing| style.text.font.letter_spacing = spacing),
		"line-height" => single(value).and_then(|token| line_height(style, token, cx)),
		_ => return None,
	};

	Some(done.into())
}

/// 文字の大きさを読む。`em` と割合は親の大きさが基準になる。
fn font_size(token: &Tok, cx: &Context<'_>) -> Option<f32> {
	let parent = cx.parent.text.font.size;

	if let Some((_, size)) = SIZES.iter().find(|(name, _)| token.is(name)) {
		return Some(*size);
	}

	if token.is("larger") {
		return Some(parent * 1.2);
	}

	if token.is("smaller") {
		return Some(parent / 1.2);
	}

	let units = super::value::Units {
		font_size: parent,
		..cx.units
	};

	units
		.length(token)
		.map(|length| length.resolve(parent))
		.filter(|size| *size >= 0.0)
}

/// 太さを読む。
fn font_weight(token: &Tok, parent: u16) -> Option<u16> {
	match token {
		Tok::Number(value) if (1.0..=1000.0).contains(value) => Some(*value as u16),
		token if token.is("normal") => Some(400),
		token if token.is("bold") => Some(700),
		token if token.is("bolder") => Some(if parent < 400 { 400 } else { 700 }),
		token if token.is("lighter") => Some(if parent > 500 { 400 } else { 100 }),
		_ => None,
	}
}

/// フォント名の一覧を、引用符を付けた1つの文字列にする。
fn family(value: &[Tok]) -> Option<String> {
	let mut names = Vec::new();

	for part in value.split(|token| *token == Tok::Comma) {
		names.push(match part {
			[Tok::Str(name)] => format!("\"{name}\""),
			[] => return None,
			words => {
				let words: Option<Vec<&str>> = words.iter().map(Tok::ident).collect();

				words?.join(" ")
			}
		});
	}

	Some(names.join(", "))
}

/// 行の高さを読む。
fn line_height(style: &mut Style, token: &Tok, cx: &Context<'_>) -> Option<()> {
	let size = style.text.font.size;
	let (height, factor) = if token.is("normal") {
		(None, None)
	} else if let Some(factor) = cx.units.number(token) {
		(Some(factor * size), Some(factor))
	} else {
		(Some(cx.units.length(token)?.resolve(size)), None)
	};

	if height.is_some_and(|height| height < 0.0) {
		return None;
	}

	style.text.font.line_height = height;
	style.text.line_height_factor = factor;
	Some(())
}

/// 行の始まりと終わりを入れ替える。
fn opposite(align: TextAlign) -> TextAlign {
	match align {
		TextAlign::Start => TextAlign::End,
		TextAlign::End => TextAlign::Start,
		other => other,
	}
}

/// 段落と、そのほかの継承するプロパティ。
fn paragraph(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let done = match name {
		"text-align" => keyword(value, ALIGN).map(|align| {
			// `left` と `right` は向きに関係しないので、後で入れ替える分を先に戻す。
			let physical = value
				.iter()
				.any(|token| token.is("left") || token.is("right"));

			style.text.align = match physical && style.text.rtl {
				true => opposite(align),
				false => align,
			};
		}),
		"direction" => {
			keyword(value, &[("ltr", false), ("rtl", true)]).map(|rtl| style.text.rtl = rtl)
		}
		"text-shadow" => text_shadows(style, value, cx).map(|shadows| style.text.shadows = shadows),
		"text-transform" => text_transform(value).map(|value| style.text.transform = value),
		"white-space" => keyword(value, WHITE_SPACE).map(|value| style.text.white_space = value),
		"tab-size" => single(value)
			.and_then(|token| match cx.units.number(token) {
				Some(count) => Some(TabSize::Spaces(count)),
				None => cx.units.pixels(token).map(TabSize::Length),
			})
			.filter(|size| {
				let (TabSize::Spaces(size) | TabSize::Length(size)) = size;

				*size >= 0.0
			})
			.map(|size| style.text.tab_size = size),
		"cursor" => keyword(value, CURSOR).map(|value| style.text.cursor = value),
		"visibility" => keyword(
			value,
			&[("visible", false), ("hidden", true), ("collapse", true)],
		)
		.map(|value| style.text.hidden = value),
		"pointer-events" => keyword(value, &[("auto", false), ("none", true)])
			.map(|value| style.text.no_pointer = value),
		"user-select" => {
			// 継承するので、`auto` は親の値に戻す。
			let inherited = cx.parent.text.select;
			let table = [
				("auto", (inherited, false)),
				("text", (UserSelect::Text, false)),
				("none", (UserSelect::None, false)),
				("all", (UserSelect::All, false)),
				("contain", (UserSelect::Text, true)),
			];

			keyword(value, &table).map(|(select, contains)| {
				style.text.select = select;
				style.paint.contains_selection = contains;
			})
		}
		"line-clamp" | "-webkit-line-clamp" => {
			line_clamp(value, cx).map(|clamp| style.paint.line_clamp = clamp)
		}
		"caret-color" => auto_color(style, value).map(|color| style.text.caret_color = color),
		"-ruvo-selection-color" => {
			auto_color(style, value).map(|color| style.text.selection_color = color)
		}
		"-ruvo-placeholder-color" => {
			auto_color(style, value).map(|color| style.text.placeholder_color = color)
		}
		// 1つ目がつまみの色。2つ目の溝は描かないので使わない。
		"scrollbar-color" if value.len() <= 2 => auto_color(style, &value[..value.len().min(1)])
			.map(|color| style.text.scrollbar_color = color),
		"-ruvo-max-font-scale" => single(value)
			.and_then(|token| match () {
				_ if token.is("none") => Some(None),
				_ if token.is("off") => Some(Some(0.0)),
				_ => cx.units.number(token).filter(|max| *max >= 1.0).map(Some),
			})
			.map(|max| style.text.max_scale = max),
		"text-overflow" => keyword(value, &[("clip", false), ("ellipsis", true)])
			.map(|value| style.paint.ellipsis = value),
		"outline" => outline(style, value, cx),
		"outline-width" => single(value)
			.and_then(|token| cx.line_width(token))
			.map(|width| style.paint.outline_line.width = width),
		"outline-style" => single(value)
			.and_then(outline_style)
			.map(|(visible, kind)| {
				let line = &mut style.paint.outline_line;

				(line.visible, line.kind) = (visible, kind);
			}),
		"outline-color" => single(value)
			.and_then(|token| color(style, token))
			.map(|color| style.paint.outline_color = Some(color)),
		"outline-offset" => single(value)
			.and_then(|token| cx.units.pixels(token))
			.map(|offset| style.paint.outline_offset = offset),
		_ => return None,
	};

	if name.starts_with("outline") {
		style.update_outline();
	}

	Some(done.into())
}

/// `text-shadow` の一覧を読む。色は、長さの前にも後にも書ける。
fn text_shadows(style: &Style, value: &[Tok], cx: &Context<'_>) -> Option<Vec<TextShade>> {
	if single(value).is_some_and(|token| token.is("none")) {
		return Some(Vec::new());
	}

	value
		.split(|token| *token == Tok::Comma)
		.map(|part| {
			let is_length = |token: &Tok| cx.units.pixels(token).is_some();
			let lengths: Vec<f32> = part.iter().filter_map(|t| cx.units.pixels(t)).collect();
			let mut colors = part.iter().filter(|token| !is_length(token));
			let written = colors.next();
			// 長さの間には、色を書けない。
			let is_joined = part.len() >= 2 && part[1..part.len() - 1].iter().all(is_length);
			let follows = written.is_none_or(|token| token.is("currentcolor"));
			let paint = match written {
				Some(token) => color(style, token)?,
				None => style.color(),
			};
			let (x, y, blur) = match lengths[..] {
				[x, y] => (x, y, 0.0),
				[x, y, blur] if blur >= 0.0 => (x, y, blur),
				_ => return None,
			};

			(colors.next().is_none() && is_joined).then(|| TextShade {
				shadow: Shadow {
					x,
					y,
					blur,
					spread: 0.0,
					color: paint,
					wide: written.map_or(style.text.wide_color, |token| {
						super::apply_paint::is_wide(style, token)
					}),
				},
				follows,
			})
		})
		.collect()
}

/// `text-transform` を読む。大文字と小文字の変え方、`full-width`、`full-size-kana` は組み合わせられる。
fn text_transform(value: &[Tok]) -> Option<TextTransform> {
	let mut transform = TextTransform::default();

	if single(value).is_some_and(|token| token.is("none")) {
		return Some(transform);
	}

	for token in value {
		let is_repeated = match token.ident()? {
			"full-width" => std::mem::replace(&mut transform.full_width, true),
			"full-size-kana" => std::mem::replace(&mut transform.full_size_kana, true),
			name => {
				let case = match name {
					"uppercase" => Case::Upper,
					"lowercase" => Case::Lower,
					"capitalize" => Case::Capitalize,
					_ => return None,
				};

				std::mem::replace(&mut transform.case, case) != Case::Keep
			}
		};

		// 同じ種類の語は、1度しか書けない。
		if is_repeated {
			return None;
		}
	}

	(!value.is_empty()).then_some(transform)
}

/// `auto` か色を読む。`auto` は `None`。
fn auto_color(style: &Style, value: &[Tok]) -> Option<Option<Color>> {
	let token = single(value)?;

	match token.is("auto") {
		true => Some(None),
		false => color(style, token).map(Some),
	}
}

/// `line-clamp: none | <行数> [no-ellipsis]` を読む。
fn line_clamp(value: &[Tok], cx: &Context<'_>) -> Option<Option<(u32, bool)>> {
	let (first, ellipsis) = match value {
		[first] => (first, true),
		[first, second] if second.is("no-ellipsis") => (first, false),
		_ => return None,
	};

	if first.is("none") {
		return Some(None);
	}

	let lines = cx.units.number(first)?;

	(lines >= 1.0 && lines.fract() == 0.0).then_some(Some((lines as u32, ellipsis)))
}

/// 輪郭を描くかどうかと、線の種類を読む。`auto` は実線として描く。
fn outline_style(token: &Tok) -> Option<(bool, LineKind)> {
	match token.ident()? {
		"auto" => Some((true, LineKind::Solid)),
		"hidden" => None,
		_ => line_style(token),
	}
}

/// `outline: 2px solid 色` を読む。`outline-offset` は変えない。
fn outline(style: &mut Style, value: &[Tok], cx: &Context<'_>) -> Option<()> {
	let (mut line, mut paint) = (Line::default(), None);

	for token in value {
		if let Some(style) = outline_style(token) {
			(line.visible, line.kind) = style;
		} else if let Some(width) = cx.line_width(token) {
			line.width = width;
		} else {
			paint = Some(color(style, token)?);
		}
	}

	style.paint.outline_line = line;
	style.paint.outline_color = paint;
	(!value.is_empty()).then_some(())
}
