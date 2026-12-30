//! 子に書かれた線の名前と番号を、指定された範囲の最初の線を0とする番号にする。

use std::collections::HashMap;
use std::rc::Rc;

use super::placement::Edge;
use crate::css::grid::{Areas, GridLine, LineName};

/// 1つの方向の、名前の付いた線。
pub struct LineMap {
	/// 名前ごとの線の番号。小さい順に並べ、重なりは除く。
	named: HashMap<String, Vec<i32>>,
	/// 指定された範囲の最後の線の番号。
	last: i32,
}

impl LineMap {
	/// 線の名前と、領域から決まる `名前-start` `名前-end` を集める。`count` は列か行の数。
	pub fn new(names: &[LineName], areas: &Areas, axis: usize, count: usize) -> Self {
		let mut named: HashMap<String, Vec<i32>> = HashMap::new();

		for (line, name) in names {
			named
				.entry(name.to_string())
				.or_default()
				.push(*line as i32);
		}

		for (name, area) in &areas.named {
			for (side, line) in ["start", "end"].iter().zip(area[axis]) {
				let lines = named.entry(format!("{name}-{side}")).or_default();

				lines.push(line as i32);
			}
		}

		for lines in named.values_mut() {
			lines.sort_unstable();
			lines.dedup();
		}

		Self {
			named,
			last: count as i32,
		}
	}

	/// 2つの線の間にある線の名前を、`from` を0とする番号と合わせて返す。
	pub fn within(&self, from: i32, to: i32) -> Vec<LineName> {
		let mut found = Vec::new();

		for (name, lines) in &self.named {
			let inside = lines.iter().filter(|line| (from..=to).contains(*line));

			found.extend(inside.map(|line| ((line - from) as usize, Rc::from(name.as_str()))));
		}

		found
	}

	/// 同じ名前の線を返す。
	fn lines(&self, name: &str) -> &[i32] {
		self.named.get(name).map_or(&[], Vec::as_slice)
	}

	/// 同じ名前の `number` 番目の線を返す。足りない分は、範囲の外の線がすべてその名前を持つとみなす。
	fn nth(&self, name: &str, number: i32) -> i32 {
		let lines = self.lines(name);
		let count = lines.len() as i32;

		if number > 0 {
			(lines.get(number as usize - 1).copied()).unwrap_or(self.last + number - count)
		} else {
			let from_end = usize::try_from(count + number).ok();

			(from_end.and_then(|index| lines.get(index)).copied()).unwrap_or(number + count)
		}
	}

	/// 領域の名前を線にする。`side` は0が始まり、1が終わり。
	fn area(&self, name: &str, side: usize) -> i32 {
		let edge = format!("{name}-{}", ["start", "end"][side]);

		(self.lines(&edge).first().copied()).unwrap_or_else(|| self.nth(name, 1))
	}

	/// 反対側の線 `from` から外へ数えて、同じ名前の `count` 番目の線を返す。
	fn span(&self, name: &str, count: i32, from: i32, side: usize) -> i32 {
		let lines = self.lines(name);
		let count = count as usize;

		if side == 0 {
			let before = lines.partition_point(|line| *line < from);

			match before.checked_sub(count) {
				Some(index) => lines[index],
				None => from.min(0) - (count - before) as i32,
			}
		} else {
			let after = &lines[lines.partition_point(|line| *line <= from)..];

			match after.get(count - 1) {
				Some(line) => *line,
				None => from.max(self.last) + (count - after.len()) as i32,
			}
		}
	}
}

/// 始まりと終わりの線を番号にする。
pub fn resolve(lines: &[GridLine; 2], map: &LineMap) -> [Edge; 2] {
	let known = [0, 1].map(|side| match &lines[side] {
		GridLine::Line(number) if *number > 0 => Some(number - 1),
		GridLine::Line(number) => Some(map.last + 1 + number),
		GridLine::Area(name) => Some(map.area(name, side)),
		GridLine::Named(name, number) => Some(map.nth(name, *number)),
		GridLine::Auto | GridLine::Span(_) | GridLine::NamedSpan(..) => None,
	});

	[0, 1].map(|side| match (&lines[side], known[side], known[1 - side]) {
		(_, Some(line), _) => Edge::Line(line),
		(GridLine::Span(count), ..) => Edge::Span((*count).into()),
		(GridLine::NamedSpan(name, count), _, Some(from)) => {
			Edge::Line(map.span(name, (*count).into(), from, side))
		}
		// 反対側の線が決まらなければ、名前では数えられない。
		(GridLine::NamedSpan(..), ..) => Edge::Span(1),
		_ => Edge::Auto,
	})
}
