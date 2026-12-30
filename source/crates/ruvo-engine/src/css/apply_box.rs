//! 大きさ、余白、Flexbox、位置のプロパティ。

use super::apply::{Applied, Context, four, keyword, side, single};
use super::style::*;
use super::token::Tok;
use super::value::Length;

const DISPLAY: &[(&str, (Display, Outer))] = &[
	("block", (Display::Block, Outer::Block)),
	("flex", (Display::Flex, Outer::Block)),
	("grid", (Display::Grid, Outer::Block)),
	("flow-root", (Display::Block, Outer::Block)),
	("contents", (Display::Contents, Outer::Block)),
	("none", (Display::None, Outer::Block)),
	("inline", (Display::Block, Outer::Inline)),
	("inline-block", (Display::Block, Outer::InlineBox)),
	("inline-flex", (Display::Flex, Outer::InlineBox)),
	("inline-grid", (Display::Grid, Outer::InlineBox)),
];
const DIRECTION: &[(&str, Direction)] = &[
	("row", Direction::Row),
	("row-reverse", Direction::RowReverse),
	("column", Direction::Column),
	("column-reverse", Direction::ColumnReverse),
];
const WRAP: &[(&str, Wrap)] = &[
	("nowrap", Wrap::NoWrap),
	("wrap", Wrap::Wrap),
	("wrap-reverse", Wrap::WrapReverse),
];
pub(super) const JUSTIFY: &[(&str, Justify)] = &[
	("normal", Justify::Stretch),
	("stretch", Justify::Stretch),
	("start", Justify::Start),
	("flex-start", Justify::FlexStart),
	("left", Justify::Left),
	("end", Justify::End),
	("flex-end", Justify::FlexEnd),
	("right", Justify::Right),
	("center", Justify::Center),
	("space-between", Justify::Between),
	("space-around", Justify::Around),
	("space-evenly", Justify::Evenly),
];
pub(super) const ALIGN: &[(&str, Align)] = &[
	("normal", Align::Stretch),
	("stretch", Align::Stretch),
	("start", Align::Start),
	("flex-start", Align::FlexStart),
	("self-start", Align::SelfStart),
	("end", Align::End),
	("flex-end", Align::FlexEnd),
	("self-end", Align::SelfEnd),
	("center", Align::Center),
	("baseline", Align::Baseline),
];
const VERTICAL_ALIGN: &[(&str, VerticalAlign)] = &[
	("baseline", VerticalAlign::Baseline),
	("sub", VerticalAlign::Sub),
	("super", VerticalAlign::Super),
	("middle", VerticalAlign::Middle),
	("text-top", VerticalAlign::TextTop),
	("text-bottom", VerticalAlign::TextBottom),
	("top", VerticalAlign::Top),
	("bottom", VerticalAlign::Bottom),
];
const CONTAINER: &[(&str, ContainerType)] = &[
	("normal", ContainerType::Normal),
	("inline-size", ContainerType::InlineSize),
	("size", ContainerType::Size),
];
const POSITION: &[(&str, Position)] = &[
	("static", Position::Static),
	("relative", Position::Relative),
	("sticky", Position::Sticky),
	("-webkit-sticky", Position::Sticky),
	("absolute", Position::Absolute),
	("fixed", Position::Fixed),
];
const FLOAT: &[(&str, Float)] = &[
	("none", Float::None),
	("left", Float::Left),
	("right", Float::Right),
];
const CLEAR: &[(&str, Clear)] = &[
	("none", Clear::None),
	("left", Clear::Left),
	("right", Clear::Right),
	("both", Clear::Both),
];
const OVERFLOW: &[(&str, Overflow)] = &[
	("visible", Overflow::Visible),
	("hidden", Overflow::Hidden),
	("clip", Overflow::Clip),
	("scroll", Overflow::Scroll),
	("auto", Overflow::Scroll),
];

const OVERSCROLL: &[(&str, Overscroll)] = &[
	("auto", Overscroll::Auto),
	("contain", Overscroll::Contain),
	("none", Overscroll::None),
];

/// `display` を読む。`inline flex` のように、外側と内側の並べ方を分けた書き方もできる。
fn display(value: &[Tok]) -> Option<(Display, Outer)> {
	let [first, second] = value else {
		return keyword(value, DISPLAY);
	};
	let is_outer = |token: &Tok| token.is("block") || token.is("inline");
	let (outer, inner) = match is_outer(first) {
		true => (first, second),
		false => (second, first),
	};
	let display = match inner.ident()? {
		"flow" | "flow-root" => Display::Block,
		"flex" => Display::Flex,
		"grid" => Display::Grid,
		_ => return None,
	};

	Some((
		display,
		match (outer.is("inline"), inner.is("flow")) {
			_ if !is_outer(outer) => return None,
			(false, _) => Outer::Block,
			(true, true) => Outer::Inline,
			(true, false) => Outer::InlineBox,
		},
	))
}

/// このファイルが扱うプロパティなら反映する。
pub fn apply(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	size(&mut style.layout, name, value, cx)
		.or_else(|| spacing(&mut style.layout, style.text.rtl, name, value, cx))
		.or_else(|| flex(&mut style.layout, name, value, cx))
		.or_else(|| placement(&mut style.layout, name, value, cx))
		.or_else(|| floating(&mut style.layout, style.text.rtl, name, value))
		.or_else(|| container(&mut style.layout, name, value))
}

/// `float` と `clear` を読む。始まりと終わりは、書く向きで左右に直す。
fn floating(layout: &mut LayoutStyle, rtl: bool, name: &str, value: &[Tok]) -> Option<Applied> {
	let is_left = match single(value) {
		Some(token) if token.is("inline-start") => Some(!rtl),
		Some(token) if token.is("inline-end") => Some(rtl),
		_ => None,
	};
	let done = match name {
		"float" => match is_left {
			Some(true) => Some(Float::Left),
			Some(false) => Some(Float::Right),
			None => keyword(value, FLOAT),
		}
		.map(|float| layout.float = float),
		"clear" => match is_left {
			Some(true) => Some(Clear::Left),
			Some(false) => Some(Clear::Right),
			None => keyword(value, CLEAR),
		}
		.map(|clear| layout.clear = clear),
		_ => return None,
	};

	Some(done.into())
}

/// `container` のプロパティ。
fn container(layout: &mut LayoutStyle, name: &str, value: &[Tok]) -> Option<Applied> {
	let done = match name {
		"container-type" => keyword(value, CONTAINER).map(|kind| layout.container = kind),
		"container-name" => names(value).map(|names| layout.container_name = names),
		"container" => {
			let mut parts = value.split(|token| *token == Tok::Delim('/'));
			let found = parts.next().and_then(names);
			let kind = match parts.next() {
				Some(kind) => keyword(kind, CONTAINER),
				None => Some(ContainerType::Normal),
			};

			found
				.zip(kind)
				.filter(|_| parts.next().is_none())
				.map(|(names, kind)| (layout.container_name, layout.container) = (names, kind))
		}
		_ => return None,
	};

	Some(done.into())
}

/// コンテナの名前の並びを読む。`none` は空になる。
fn names(value: &[Tok]) -> Option<Vec<std::rc::Rc<str>>> {
	if single(value).is_some_and(|token| token.is("none")) {
		return Some(Vec::new());
	}

	let name = |token: &Tok| match token {
		Tok::Ident(name) => Some(name.clone()),
		_ => None,
	};
	let names = value.iter().map(name).collect::<Option<Vec<_>>>()?;

	(!names.is_empty()).then_some(names)
}

/// 大きさのプロパティ。
fn size(layout: &mut LayoutStyle, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let target = match name {
		"width" => &mut layout.width,
		"height" => &mut layout.height,
		"min-width" => &mut layout.min_width,
		"min-height" => &mut layout.min_height,
		"max-width" => &mut layout.max_width,
		"max-height" => &mut layout.max_height,
		"aspect-ratio" => {
			let ratio = match value {
				[token] if token.is("auto") => Some(None),
				[width] => cx.units.number(width).map(Some),
				[width, Tok::Delim('/'), height] => cx
					.units
					.number(width)
					.zip(cx.units.number(height))
					.map(|(width, height)| Some(width / height)),
				_ => None,
			};
			let ratio = ratio.filter(|r| r.is_none_or(|r| r.is_finite() && r > 0.0));

			return Some(ratio.map(|ratio| layout.aspect_ratio = ratio).into());
		}
		"box-sizing" => {
			let table = [("border-box", true), ("content-box", false)];

			return Some(
				keyword(value, &table)
					.map(|on| layout.border_box = on)
					.into(),
			);
		}
		_ => return None,
	};
	let length = single(value).and_then(|token| {
		if token.is("none") && name.starts_with("max") {
			return Some(None);
		}

		if token.is("auto") {
			return (!name.starts_with("max")).then_some(None);
		}

		cx.positive(token).map(Some)
	});

	Some(length.map(|length| *target = length).into())
}

/// 余白とgapのプロパティ。
fn spacing(
	layout: &mut LayoutStyle,
	rtl: bool,
	name: &str,
	value: &[Tok],
	cx: &Context<'_>,
) -> Option<Applied> {
	let done = match name {
		"margin" => four(value, |token| cx.auto_length(token)).map(|all| layout.margin = all),
		"padding" => four(value, |token| cx.positive(token)).map(|all| layout.padding = all),
		"gap" => match value {
			[both] => cx.positive(both).map(|gap| (gap, gap)),
			[row, column] => cx.positive(row).zip(cx.positive(column)),
			_ => None,
		}
		.map(|(row, column)| {
			(layout.row_gap, layout.column_gap) = (row, column);
			(layout.own_row_gap, layout.own_column_gap) = (true, true);
		}),
		"row-gap" => one(value, cx).map(|gap| (layout.row_gap, layout.own_row_gap) = (gap, true)),
		"column-gap" => {
			one(value, cx).map(|gap| (layout.column_gap, layout.own_column_gap) = (gap, true))
		}
		_ => {
			let (kind, part) = name.split_once('-')?;
			let sides = edges(part, rtl)?;

			match kind {
				"margin" => pair(value, |token| cx.auto_length(token))
					.map(|values| set(&mut layout.margin, sides, values)),
				"padding" => pair(value, |token| cx.positive(token))
					.map(|values| set(&mut layout.padding, sides, values)),
				"inset" => pair(value, |token| cx.auto_length(token))
					.map(|values| set(&mut layout.inset, sides, values)),
				_ => return None,
			}
		}
	};

	Some(done.into())
}

/// `left` や `inline-start` のような、辺の名前の後半を辺の番号にする。
pub(super) fn edges(part: &str, rtl: bool) -> Option<&'static [usize]> {
	Some(match (part, rtl) {
		("top" | "block-start", _) => &[0],
		("right", _) | ("inline-end", false) | ("inline-start", true) => &[1],
		("bottom" | "block-end", _) => &[2],
		("left", _) | ("inline-start", false) | ("inline-end", true) => &[3],
		("block", _) => &[0, 2],
		("inline", false) => &[3, 1],
		("inline", true) => &[1, 3],
		_ => return None,
	})
}

/// 負でない長さを1つ読む。
fn one(value: &[Tok], cx: &Context<'_>) -> Option<Length> {
	cx.positive(single(value)?)
}

/// 1つか2つの値を、始まりと終わりの2つにする。
fn pair<T: Copy>(value: &[Tok], read: impl Fn(&Tok) -> Option<T>) -> Option<[T; 2]> {
	match value {
		[both] => read(both).map(|both| [both; 2]),
		[start, end] => Some([read(start)?, read(end)?]),
		_ => None,
	}
}

/// 指定した辺に値を入れる。
fn set<T: Copy>(target: &mut [T; 4], sides: &[usize], values: [T; 2]) {
	for (side, value) in sides.iter().zip(values) {
		target[*side] = value;
	}
}

/// Flexboxのプロパティ。
fn flex(layout: &mut LayoutStyle, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let number = || single(value).and_then(|token| cx.units.number(token));
	let done = match name {
		"display" => display(value).map(|(display, outer)| {
			layout.display = display;
			layout.outer = outer;
			layout.flow_root = value.iter().any(|token| token.is("flow-root"));
			// 既定が縦並びの要素でも、`display: flex` と書けばCSSの初期値の横並びになる。
			layout.direction = Direction::Row;
		}),
		"flex-direction" => keyword(value, DIRECTION).map(|value| layout.direction = value),
		"flex-wrap" => keyword(value, WRAP).map(|value| layout.wrap = value),
		"flex-flow" => value.iter().try_for_each(|token| {
			let token = std::slice::from_ref(token);

			keyword(token, DIRECTION)
				.map(|value| layout.direction = value)
				.or_else(|| keyword(token, WRAP).map(|value| layout.wrap = value))
		}),
		"justify-content" => keyword(value, JUSTIFY).map(|value| layout.justify_content = value),
		"align-content" => align_content(value).map(|value| layout.align_content = value),
		"align-items" => keyword(value, ALIGN).map(|value| layout.align_items = value),
		"align-self" => match value {
			[token] if token.is("auto") => Some(None),
			_ => keyword(value, ALIGN).map(Some),
		}
		.map(|value| layout.align_self = value),
		"vertical-align" => keyword(value, VERTICAL_ALIGN)
			.or_else(|| {
				let length = single(value).and_then(|token| cx.units.length(token))?;

				Some(VerticalAlign::Raise(length))
			})
			.map(|value| layout.vertical_align = value),
		"order" => number().map(|value| layout.order = value as i32),
		"flex-grow" => number()
			.filter(|value| *value >= 0.0)
			.map(|value| layout.grow = value),
		"flex-shrink" => number()
			.filter(|value| *value >= 0.0)
			.map(|value| layout.shrink = value),
		"flex-basis" => single(value)
			.and_then(|token| basis(token, cx))
			.map(|(value, percent)| (layout.basis, layout.basis_percent) = (value, percent)),
		"flex" => flex_shorthand(layout, value, cx),
		_ => return None,
	};

	Some(done.into())
}

/// `flex-basis` の値と、割合かどうかを読む。`content` は `auto` と同じに扱う。
fn basis(token: &Tok, cx: &Context<'_>) -> Option<(Option<Length>, bool)> {
	if token.is("auto") || token.is("content") {
		return Some((None, false));
	}

	let length = cx.positive(token)?;
	let percent = matches!(token, Tok::Percent(_)) || length.has_percent();

	Some((Some(length), percent))
}

/// `flex: 1 1 auto` の省略形を読む。
fn flex_shorthand(layout: &mut LayoutStyle, value: &[Tok], cx: &Context<'_>) -> Option<()> {
	let (mut grow, mut shrink, mut size) = (None, None, None);

	match value {
		[token] if token.is("none") => {
			(grow, shrink, size) = (Some(0.0), Some(0.0), Some((None, false)))
		}
		[token] if token.is("auto") => (grow, size) = (Some(1.0), Some((None, false))),
		[token] if token.is("initial") => (grow, size) = (Some(0.0), Some((None, false))),
		_ => {
			for token in value {
				match cx.units.number(token) {
					Some(number) if grow.is_none() => grow = Some(number),
					Some(number) if shrink.is_none() => shrink = Some(number),
					_ if size.is_none() => size = Some(basis(token, cx)?),
					_ => return None,
				}
			}
		}
	}

	layout.grow = grow.unwrap_or(1.0);
	layout.shrink = shrink.unwrap_or(1.0);
	(layout.basis, layout.basis_percent) = size.unwrap_or((Some(Length::percent(0.0)), true));
	(!value.is_empty() && layout.grow >= 0.0 && layout.shrink >= 0.0).then_some(())
}

/// 位置とはみ出しのプロパティ。
fn placement(
	layout: &mut LayoutStyle,
	name: &str,
	value: &[Tok],
	cx: &Context<'_>,
) -> Option<Applied> {
	let done = match name {
		"position" => keyword(value, POSITION).map(|value| layout.position = value),
		"inset" => four(value, |token| cx.auto_length(token)).map(|all| layout.inset = all),
		"overflow" => match value {
			[_] => keyword(value, OVERFLOW).map(|both| (both, both)),
			[x, y] => keyword(std::slice::from_ref(x), OVERFLOW)
				.zip(keyword(std::slice::from_ref(y), OVERFLOW)),
			_ => None,
		}
		.map(|(x, y)| (layout.overflow_x, layout.overflow_y) = (x, y)),
		"overflow-x" => keyword(value, OVERFLOW).map(|value| layout.overflow_x = value),
		"overflow-y" => keyword(value, OVERFLOW).map(|value| layout.overflow_y = value),
		"overscroll-behavior" => match value {
			[_] => keyword(value, OVERSCROLL).map(|both| (both, both)),
			[x, y] => keyword(std::slice::from_ref(x), OVERSCROLL)
				.zip(keyword(std::slice::from_ref(y), OVERSCROLL)),
			_ => None,
		}
		.map(|(x, y)| (layout.overscroll_x, layout.overscroll_y) = (x, y)),
		"overscroll-behavior-x" => {
			keyword(value, OVERSCROLL).map(|value| layout.overscroll_x = value)
		}
		"overscroll-behavior-y" => {
			keyword(value, OVERSCROLL).map(|value| layout.overscroll_y = value)
		}
		_ => {
			let side = side(name)?;

			single(value)
				.and_then(|token| cx.auto_length(token))
				.map(|length| layout.inset[side] = length)
		}
	};

	Some(done.into())
}

/// `align-content` の値を読む。縦の揃え方なので、`left` と `right` は使えない。
pub(super) fn align_content(value: &[Tok]) -> Option<Justify> {
	keyword(value, JUSTIFY).filter(|value| !matches!(value, Justify::Left | Justify::Right))
}
