//! Gridのプロパティと、行と列をまとめて揃える省略形。

use std::rc::Rc;

use super::apply::{Applied, Context, keyword, single};
use super::apply_box::{ALIGN, JUSTIFY, align_content};
use super::grid::{GridLine, GridStyle, MAX_TRACKS};
use super::grid_template::{
	areas, auto_tracks, grid_shorthand, integer, positive_integer, template, template_shorthand,
};
use super::style::{Align, LayoutStyle, Style};
use super::token::Tok;

/// `justify-items` などで、`ALIGN` に加えて使える値。
const SIDES: &[(&str, Align)] = &[("left", Align::Left), ("right", Align::Right)];

/// このファイルが扱うプロパティなら反映する。
pub fn apply(style: &mut Style, name: &str, value: &[Tok], cx: &Context<'_>) -> Option<Applied> {
	let layout = &mut style.layout;
	let done = match name {
		"grid-template-columns" => template(value, cx).map(|list| grid(layout).columns = list),
		"grid-template-rows" => template(value, cx).map(|list| grid(layout).rows = list),
		"grid-template-areas" => areas(value).map(|areas| grid(layout).areas = areas),
		"grid-template" => template_shorthand(grid(layout), value, cx),
		"grid" => grid_shorthand(value, cx).map(|value| *grid(layout) = value),
		"grid-auto-columns" => auto_tracks(value, cx).map(|list| grid(layout).auto_columns = list),
		"grid-auto-rows" => auto_tracks(value, cx).map(|list| grid(layout).auto_rows = list),
		"grid-auto-flow" => flow(value).map(|(column, dense)| {
			let grid = grid(layout);

			(grid.column_flow, grid.dense) = (column, dense);
		}),
		"grid-column" => lines(value, cx).map(|lines: [_; 2]| layout.grid_column = lines),
		"grid-row" => lines(value, cx).map(|lines: [_; 2]| layout.grid_row = lines),
		"grid-area" => lines(value, cx).map(|[row, column, row_end, column_end]| {
			layout.grid_row = [row, row_end];
			layout.grid_column = [column, column_end];
		}),
		"grid-column-start" => line(value, cx).map(|line| layout.grid_column[0] = line),
		"grid-column-end" => line(value, cx).map(|line| layout.grid_column[1] = line),
		"grid-row-start" => line(value, cx).map(|line| layout.grid_row[0] = line),
		"grid-row-end" => line(value, cx).map(|line| layout.grid_row[1] = line),
		"justify-items" => justify(value).map(|align| layout.justify_items = align),
		"justify-self" => optional(value, justify).map(|align| layout.justify_self = align),
		"place-items" => both(value).and_then(|(align, across)| {
			layout.align_items = keyword(align, ALIGN)?;
			layout.justify_items = justify(across)?;
			Some(())
		}),
		"place-self" => both(value).and_then(|(align, across)| {
			layout.align_self = optional(align, |value| keyword(value, ALIGN))?;
			layout.justify_self = optional(across, justify)?;
			Some(())
		}),
		"place-content" => both(value).and_then(|(align, across)| {
			layout.align_content = align_content(align)?;
			layout.justify_content = keyword(across, JUSTIFY)?;
			Some(())
		}),
		_ => return None,
	};

	Some(done.into())
}

/// 書き換えられるGridの指定を返す。
pub(super) fn grid(layout: &mut LayoutStyle) -> &mut GridStyle {
	Rc::make_mut(layout.grid.get_or_insert_default())
}

/// 横の揃え方を読む。
fn justify(value: &[Tok]) -> Option<Align> {
	keyword(value, ALIGN).or_else(|| keyword(value, SIDES))
}

/// `auto` を `None` として、揃え方を読む。
fn optional(value: &[Tok], read: fn(&[Tok]) -> Option<Align>) -> Option<Option<Align>> {
	match value {
		[token] if token.is("auto") => Some(None),
		_ => read(value).map(Some),
	}
}

/// 縦と横の値に分ける。1つだけなら両方に使う。
fn both(value: &[Tok]) -> Option<(&[Tok], &[Tok])> {
	match value.len() {
		1 => Some((value, value)),
		2 => Some(value.split_at(1)),
		_ => None,
	}
}

/// `grid-auto-flow` を、縦に並べるかと、空きを埋めるかの組にする。
fn flow(value: &[Tok]) -> Option<(bool, bool)> {
	let (mut column, mut dense) = (None, false);

	for token in value {
		match token.ident()? {
			"row" if column.is_none() => column = Some(false),
			"column" if column.is_none() => column = Some(true),
			"dense" if !dense => dense = true,
			_ => return None,
		}
	}

	Some((column.unwrap_or(false), dense))
}

/// `/` で区切った線を読む。書かれていない線は、対になる線が名前だけならその名前、違えば `auto` にする。
fn lines<const N: usize>(value: &[Tok], cx: &Context<'_>) -> Option<[GridLine; N]> {
	let mut lines: [GridLine; N] = std::array::from_fn(|_| GridLine::Auto);
	let mut count = 0;

	for part in value.split(|token| *token == Tok::Delim('/')) {
		*lines.get_mut(count)? = line(part, cx)?;
		count += 1;
	}

	for index in count..N {
		// 始まりの線が前半、終わりの線が後半に並ぶ。
		let source = &lines[index.saturating_sub(N / 2)];

		if let GridLine::Area(name) = source {
			lines[index] = GridLine::Area(name.clone());
		}
	}

	Some(lines)
}

/// `auto`、線の番号、名前、`span` の組み合わせを読む。
fn line(value: &[Tok], cx: &Context<'_>) -> Option<GridLine> {
	if single(value).is_some_and(|token| token.is("auto")) {
		return Some(GridLine::Auto);
	}

	let limit = MAX_TRACKS as i32;
	let (mut span, mut number, mut name) = (false, None, None);

	for token in value {
		match token {
			token if token.is("span") && !span => span = true,
			token if token.is("span") || token.is("auto") => return None,
			Tok::Ident(ident) if name.is_none() => name = Some(ident.clone()),
			token if number.is_none() && span => {
				number = Some(positive_integer(token, cx)?.min(MAX_TRACKS) as i32);
			}
			token if number.is_none() => {
				number = Some(integer(token, cx)?.clamp(-limit, limit));
			}
			_ => return None,
		}
	}

	Some(match (span, number, name) {
		(false, Some(number), None) => GridLine::Line(number),
		(false, None, Some(name)) => GridLine::Area(name),
		(false, Some(number), Some(name)) => GridLine::Named(name, number),
		(true, Some(count), None) => GridLine::Span(u16::try_from(count).ok()?),
		(true, count, Some(name)) => {
			GridLine::NamedSpan(name, u16::try_from(count.unwrap_or(1)).ok()?)
		}
		_ => return None,
	})
}
