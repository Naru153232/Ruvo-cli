//! Gridの列と行の一覧、領域、それらをまとめて書く省略形を読む。

use std::rc::Rc;

use super::apply::{Context, single};
use super::grid::*;
use super::token::Tok;

/// 名前付きの列か行。
type Named = (Vec<TrackSize>, Vec<LineName>);

/// 列か行の一覧を読む。
pub fn template(value: &[Tok], cx: &Context<'_>) -> Option<TrackList> {
	let mut list = TrackList::default();

	if single(value).is_some_and(|token| token.is("none")) {
		return Some(list);
	}

	if let Some((first, names)) = value.split_first()
		&& first.is("subgrid")
	{
		list.subgrid = Some(subgrid_names(names, cx)?);
		return Some(list);
	}

	for token in value {
		let line = list.tracks.len();

		match token {
			Tok::Names(names) => list
				.names
				.extend(names.iter().map(|name| (line, name.clone()))),
			Tok::Func(name, args) if &**name == "repeat" => repeat(&mut list, args, cx)?,
			token => list.tracks.push(track(token, cx)?),
		}
	}

	let is_empty = list.tracks.is_empty() && list.repeat.is_none();

	list.tracks.truncate(MAX_TRACKS);
	let last = list.tracks.len();

	list.names.retain(|(line, _)| *line <= last);
	list.names.truncate(MAX_NAMES);

	if let Some(repeat) = &mut list.repeat {
		// 切り詰めた一覧の外に挿入しないようにする。
		repeat.at = repeat.at.min(last);
		repeat.names_before = repeat.names_before.min(list.names.len());
	}

	// 繰り返す回数を決められるように、中身で決まる大きさとは組み合わせられない。
	let fixed = |tracks: &[TrackSize]| tracks.iter().all(TrackSize::is_fixed);
	let valid =
		(list.repeat.as_ref()).is_none_or(|repeat| fixed(&repeat.tracks) && fixed(&list.tracks));

	(valid && !is_empty).then_some(list)
}

/// `subgrid` の後の、線の名前の並びを読む。
fn subgrid_names(value: &[Tok], cx: &Context<'_>) -> Option<SubgridNames> {
	let mut names = SubgridNames::default();

	for token in value {
		let (name, args) = match token {
			Tok::Names(line) => {
				names.lines.push(line.clone());
				continue;
			}
			Tok::Func(name, args) => (name, args),
			_ => return None,
		};
		let [count, Tok::Comma, lines @ ..] = &args[..] else {
			return None;
		};
		let lines: Vec<Vec<Rc<str>>> = lines
			.iter()
			.map(|token| match token {
				Tok::Names(line) => Some(line.clone()),
				_ => None,
			})
			.collect::<Option<_>>()?;

		if &**name != "repeat" || lines.is_empty() {
			return None;
		}

		if count.is("auto-fill") {
			if names.repeat.is_some() {
				return None;
			}

			names.repeat = Some((names.lines.len(), lines));
			continue;
		}

		for _ in 0..positive_integer(count, cx)?.min(MAX_TRACKS) {
			if names.lines.len() > MAX_TRACKS {
				break;
			}

			names.lines.extend(lines.iter().cloned());
		}
	}

	Some(names)
}

/// `repeat()` の引数を読み、`list` に加える。
fn repeat(list: &mut TrackList, args: &[Tok], cx: &Context<'_>) -> Option<()> {
	let [count, Tok::Comma, tracks @ ..] = args else {
		return None;
	};
	let (tracks, names) = named_tracks(tracks, cx)?;

	if count.is("auto-fill") || count.is("auto-fit") {
		let repeat = AutoRepeat {
			at: list.tracks.len(),
			names_before: list.names.len(),
			tracks,
			names,
			fit: count.is("auto-fit"),
		};

		return list.repeat.replace(repeat).is_none().then_some(());
	}

	for _ in 0..positive_integer(count, cx)?.min(MAX_TRACKS) {
		let start = list.tracks.len();

		if start >= MAX_TRACKS || list.names.len() >= MAX_NAMES {
			break;
		}

		let names = names
			.iter()
			.map(|(line, name)| (start + line, name.clone()));

		list.names.extend(names);
		list.tracks.extend(&tracks);
	}

	Some(())
}

/// 繰り返しを含まない、線の名前と1つ以上の大きさを読む。
fn named_tracks(value: &[Tok], cx: &Context<'_>) -> Option<Named> {
	let (mut tracks, mut lines) = (Vec::new(), Vec::new());

	for token in value {
		match token {
			Tok::Names(names) => {
				lines.extend(names.iter().map(|name| (tracks.len(), name.clone())));
			}
			token => tracks.push(track(token, cx)?),
		}
	}

	(1..=MAX_TRACKS)
		.contains(&tracks.len())
		.then_some((tracks, lines))
}

/// 繰り返しを含まない、1つ以上の大きさを読む。
pub fn auto_tracks(value: &[Tok], cx: &Context<'_>) -> Option<Vec<TrackSize>> {
	let tracks: Vec<_> = value
		.iter()
		.map(|token| track(token, cx))
		.collect::<Option<_>>()?;

	(1..=MAX_TRACKS).contains(&tracks.len()).then_some(tracks)
}

/// 列か行の大きさを1つ読む。
fn track(token: &Tok, cx: &Context<'_>) -> Option<TrackSize> {
	if let Tok::Func(name, args) = token {
		match (&**name, &args[..]) {
			("minmax", [min, Tok::Comma, max]) => {
				let min = breadth(min, cx).filter(|min| !matches!(min, Breadth::Flex(_)))?;

				return Some(TrackSize {
					min,
					max: breadth(max, cx)?,
					limit: None,
				});
			}
			("fit-content", [limit]) => {
				return Some(TrackSize {
					min: Breadth::Auto,
					max: Breadth::MaxContent,
					limit: Some(cx.positive(limit)?),
				});
			}
			_ => {}
		}
	}

	Some(match breadth(token, cx)? {
		// 中身より小さくしないために、最小は `auto` にする。
		max @ Breadth::Flex(_) => TrackSize {
			min: Breadth::Auto,
			max,
			limit: None,
		},
		size => TrackSize::same(size),
	})
}

/// 大きさの片方の端を読む。
fn breadth(token: &Tok, cx: &Context<'_>) -> Option<Breadth> {
	match token {
		Tok::Dim(factor, unit) if &**unit == "fr" => {
			(factor.is_finite() && *factor >= 0.0).then_some(Breadth::Flex(*factor))
		}
		token if token.is("auto") => Some(Breadth::Auto),
		token if token.is("min-content") => Some(Breadth::MinContent),
		token if token.is("max-content") => Some(Breadth::MaxContent),
		token => cx.positive(token).map(Breadth::Fixed),
	}
}

/// 0でない整数を読む。
pub fn integer(token: &Tok, cx: &Context<'_>) -> Option<i32> {
	let value = cx.units.number(token)?;

	(value.fract() == 0.0 && value != 0.0).then_some(value as i32)
}

/// 1以上の整数を読む。
pub fn positive_integer(token: &Tok, cx: &Context<'_>) -> Option<usize> {
	usize::try_from(integer(token, cx)?).ok()
}

/// `grid-template-areas` を読む。同じ名前のますが長方形にならなければ `None`。
pub fn areas(value: &[Tok]) -> Option<Areas> {
	if single(value).is_some_and(|token| token.is("none")) {
		return Some(Areas::default());
	}

	let rows = value.iter().map(|token| match token {
		Tok::Str(row) => Some(row),
		_ => None,
	});

	read_areas(&rows.collect::<Option<Vec<_>>>()?)
}

/// 行ごとの文字列から領域を作る。
fn read_areas(rows: &[&Rc<str>]) -> Option<Areas> {
	let rows: Vec<Vec<&str>> = rows.iter().map(|row| cells(row)).collect();
	let width = rows.first()?.len();

	if rows.len() > MAX_TRACKS
		|| !(1..=MAX_TRACKS).contains(&width)
		|| rows.iter().any(|row| row.len() != width)
	{
		return None;
	}

	let mut found: std::collections::HashMap<&str, ([[usize; 2]; 2], usize)> = Default::default();

	for (y, row) in rows.iter().enumerate() {
		for (x, name) in row.iter().enumerate() {
			if name.starts_with('.') {
				continue;
			}

			let (area, count) = found.entry(*name).or_insert(([[x, x + 1], [y, y + 1]], 0));

			area[0] = [area[0][0].min(x), area[0][1].max(x + 1)];
			area[1][1] = y + 1;
			*count += 1;
		}
	}

	let mut named = Vec::with_capacity(found.len());

	for (name, (area, count)) in found {
		let [columns, rows] = area.map(|[start, end]| end - start);

		// 囲む長方形のますの数と違えば、欠けたますがある。
		if columns * rows != count {
			return None;
		}

		named.push((name.into(), area));
	}

	// 同じ指定を等しいと判定できるように、順番をそろえる。
	crate::sort::by(&mut named, Ord::cmp);
	Some(Areas {
		named,
		size: [width, rows.len()],
	})
}

/// 1行を、名前か空のます(続いた点)に分ける。
fn cells(row: &str) -> Vec<&str> {
	let mut cells = Vec::new();

	for word in row.split_whitespace() {
		let mut start = 0;
		let mut previous = None;

		for (at, character) in word.char_indices() {
			let is_dot = character == '.';

			if previous.is_some_and(|previous| previous != is_dot) {
				cells.push(&word[start..at]);
				start = at;
			}

			previous = Some(is_dot);
		}

		cells.push(&word[start..]);
	}

	cells
}

/// `/` の前と後ろに分ける。
fn halves(value: &[Tok]) -> Option<(&[Tok], &[Tok])> {
	let at = value.iter().position(|token| *token == Tok::Delim('/'))?;

	Some((&value[..at], &value[at + 1..]))
}

/// `grid-template` を読み、列、行、領域を入れ替える。
pub fn template_shorthand(grid: &mut GridStyle, value: &[Tok], cx: &Context<'_>) -> Option<()> {
	let has_areas = value.iter().any(|token| matches!(token, Tok::Str(_)));

	(grid.columns, grid.rows, grid.areas) = if has_areas {
		let (rows, columns) = halves(value).unwrap_or((value, &[]));
		let columns = match columns {
			[] if halves(value).is_some() => return None,
			[] => TrackList::default(),
			columns => template(columns, cx)?,
		};
		let (rows, areas) = drawn_rows(rows, cx)?;

		(columns, rows, areas)
	} else if single(value).is_some_and(|token| token.is("none")) {
		Default::default()
	} else {
		let (rows, columns) = halves(value)?;

		(
			template(columns, cx)?,
			template(rows, cx)?,
			Areas::default(),
		)
	};
	Some(())
}

/// 行ごとの領域の文字列と、その後に書いた高さを読む。高さがなければ `auto` にする。
fn drawn_rows(value: &[Tok], cx: &Context<'_>) -> Option<(TrackList, Areas)> {
	let mut list = TrackList::default();
	let mut rows = Vec::new();
	// 最後の行に、高さをもう書いたか。
	let mut sized = false;

	for token in value {
		match token {
			Tok::Names(names) => {
				let line = rows.len();

				list.names
					.extend(names.iter().map(|name| (line, name.clone())));
			}
			Tok::Str(row) => {
				rows.push(row);
				list.tracks.push(TrackSize::AUTO);
				sized = false;
			}
			token => {
				let size = track(token, cx)?;
				let last = list.tracks.last_mut().filter(|_| !sized)?;

				*last = size;
				sized = true;
			}
		}
	}

	Some((list, read_areas(&rows)?))
}

/// `grid` を読む。書かなかった値はすべて初期値になる。
pub fn grid_shorthand(value: &[Tok], cx: &Context<'_>) -> Option<GridStyle> {
	let mut grid = GridStyle::default();
	let is_flow = |token: &Tok| token.is("auto-flow") || token.is("dense");
	let Some((rows, columns)) = halves(value).filter(|_| value.iter().any(is_flow)) else {
		template_shorthand(&mut grid, value, cx)?;
		return Some(grid);
	};
	// 自動で増やす側だけに `auto-flow` を書く。
	let column_flow = columns.iter().any(is_flow);
	let (auto, list) = if column_flow {
		(columns, rows)
	} else {
		(rows, columns)
	};

	if list.iter().any(is_flow) || !auto.iter().any(|token| token.is("auto-flow")) {
		return None;
	}

	let (words, sizes): (Vec<Tok>, Vec<Tok>) = auto.iter().cloned().partition(is_flow);
	let list = template(list, cx)?;
	let sizes = if sizes.is_empty() {
		vec![TrackSize::AUTO]
	} else {
		auto_tracks(&sizes, cx)?
	};

	(grid.column_flow, grid.dense) = (column_flow, words.len() == 2);

	if words.len() > 2 || (grid.dense && !words.iter().any(|token| token.is("dense"))) {
		return None;
	}

	if column_flow {
		(grid.rows, grid.auto_columns) = (list, sizes);
	} else {
		(grid.columns, grid.auto_rows) = (list, sizes);
	}

	Some(grid)
}
