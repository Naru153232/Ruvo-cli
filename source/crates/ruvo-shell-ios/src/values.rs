//! 色と、選んだ日の一覧を、[`ruvo_platform::Control`] の文字の値と相互に直す。

use std::collections::BTreeSet;

use ruvo_platform::parse_date;

/// 年、月、日。並べると日付の順になる。
pub type Day = (isize, isize, isize);

/// `#rrggbb` か `#rrggbbaa` を、0 から 1 の赤、緑、青、不透明度にする。
#[must_use]
pub fn parse_color(text: &str) -> Option<[f64; 4]> {
	let digits = text.strip_prefix('#')?;

	if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
		return None;
	}

	let number = u32::from_str_radix(digits, 16).ok()?;
	let number = if digits.len() == 6 {
		number << 8 | 0xff
	} else {
		number
	};

	Some(number.to_be_bytes().map(|part| f64::from(part) / 255.0))
}

/// 0 から 1 の赤、緑、青、不透明度を `#rrggbbaa` にする。広い色域の、範囲の外の値は端に寄せる。
#[must_use]
pub fn format_color(color: [f64; 4]) -> String {
	let [r, g, b, a] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);

	format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

/// 日付を年、月、日に分ける。暦にない日は `None`。
fn parse_day(text: &str) -> Option<Day> {
	parse_date(text)?;

	let mut parts = text.splitn(3, '-').map(|part| part.parse().ok());

	Some((parts.next()??, parts.next()??, parts.next()??))
}

/// コンマで並べた日付を読む。読めない日と、`min` から `max` の外の日は除く。
#[must_use]
pub fn parse_days(text: &str, min: &str, max: &str) -> BTreeSet<Day> {
	let (min, max) = (parse_day(min), parse_day(max));

	text.split(',')
		.filter_map(|part| parse_day(part.trim()))
		.filter(|day| min.is_none_or(|min| min <= *day) && max.is_none_or(|max| *day <= max))
		.collect()
}

/// 日付を早い順にコンマで並べる。
#[must_use]
pub fn format_days(days: &BTreeSet<Day>) -> String {
	let days: Vec<_> = days
		.iter()
		.map(|(year, month, day)| format!("{year:04}-{month:02}-{day:02}"))
		.collect();

	days.join(",")
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 色は書き戻すと同じになり、読めない文字は断る。
	#[test]
	fn converts_colors() {
		for text in ["#00000000", "#12ab7f80", "#ffffffff"] {
			assert_eq!(parse_color(text).map(format_color).as_deref(), Some(text));
		}

		assert_eq!(
			parse_color("#FF8000").map(format_color).as_deref(),
			Some("#ff8000ff")
		);
		assert_eq!(format_color([1.2, -0.1, 0.5, 1.0]), "#ff0080ff");

		for text in ["", "red", "#fff", "#+1234567", "#12345g", "#あい"] {
			assert_eq!(parse_color(text), None, "{text}");
		}
	}

	/// 日は順番に並べ、重なり、暦にない日、範囲の外を除く。
	#[test]
	fn converts_days() {
		let read = |text, min, max| format_days(&parse_days(text, min, max));

		assert_eq!(
			read("2026-12-27, 2026-01-05,2026-12-27,2026-02-30,x", "", ""),
			"2026-01-05,2026-12-27"
		);
		assert_eq!(
			read(
				"2026-01-04,2026-01-05,2026-01-06,2026-01-07",
				"2026-01-05",
				"2026-01-06"
			),
			"2026-01-05,2026-01-06"
		);
		assert_eq!(read("", "", ""), "");
	}
}
