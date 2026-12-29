//! 日付と時刻の文字と、OS の日時の変換。
//!
//! 文字は `YYYY-MM-DD`、`HH:MM`、`YYYY-MM-DDTHH:MM` のどれかで、端末の時差は加えない。

use windows::Win32::Foundation::SYSTEMTIME;

/// 日付の部品が扱える最初の年。
const FIRST_YEAR: u16 = 1601;

/// 時刻だけの値に付ける日付。部品には、暦にある日付を渡す決まりになっている。
const ANY_DAY: (u16, u16, u16) = (2000, 1, 1);

/// 文字に含まれる項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MomentKind {
	Date,
	Time,
	DateTime,
}

/// `separator` で区切った数を、すべて読む。数が違えば `None`。
fn numbers<const N: usize>(text: &str, separator: char) -> Option<[u16; N]> {
	let mut parts = text.split(separator).map(|part| part.parse().ok());
	let mut found = [0; N];

	for number in &mut found {
		*number = parts.next()??;
	}

	parts.next().is_none().then_some(found)
}

/// 文字を OS の日時にする。形が違うか、扱えない年なら `None`。
pub fn parse(text: &str) -> Option<SYSTEMTIME> {
	let (date, time) = match text.split_once('T') {
		Some((date, time)) => (Some(date), Some(time)),
		None if text.contains(':') => (None, Some(text)),
		None => (Some(text), None),
	};
	let (year, month, day) = match date {
		Some(date) => numbers(date, '-').map(|[year, month, day]| (year, month, day))?,
		None => ANY_DAY,
	};
	let [hour, minute] = match time {
		Some(time) => numbers(time, ':')?,
		None => [0, 0],
	};
	let is_known = year >= FIRST_YEAR
		&& (1..=12).contains(&month)
		&& (1..=31).contains(&day)
		&& hour < 24
		&& minute < 60;

	is_known.then_some(SYSTEMTIME {
		wYear: year,
		wMonth: month,
		wDay: day,
		wHour: hour,
		wMinute: minute,
		..Default::default()
	})
}

/// OS の日時を文字にする。
pub fn text(kind: MomentKind, time: &SYSTEMTIME) -> String {
	let date = format!("{:04}-{:02}-{:02}", time.wYear, time.wMonth, time.wDay);
	let clock = format!("{:02}:{:02}", time.wHour, time.wMinute);

	match kind {
		MomentKind::Date => date,
		MomentKind::Time => clock,
		MomentKind::DateTime => format!("{date}T{clock}"),
	}
}

/// 分を刻みに合わせる。1つ動かしたときは、動かした向きの次の刻みに進める。
pub fn snap(before: u16, now: u16, step: u8) -> u16 {
	let step = u16::from(step);

	if step <= 1 || 60 % step != 0 || now.is_multiple_of(step) {
		return now;
	}

	let is_up = now == (before + 1) % 60 || now > before && now != (before + 59) % 60;
	let below = now / step * step;

	if is_up { (below + step) % 60 } else { below }
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 3つの形とも、OS の日時にして戻すと同じ文字になる。
	#[test]
	fn converts_moments() {
		for (kind, given) in [
			(MomentKind::Date, "2026-12-27"),
			(MomentKind::Time, "09:05"),
			(MomentKind::DateTime, "2026-12-27T23:59"),
		] {
			assert_eq!(
				parse(given).map(|time| text(kind, &time)).as_deref(),
				Some(given)
			);
		}

		for given in [
			"",
			"1600-12-31",
			"2026-12",
			"24:00",
			"2026-13-01",
			"9",
			"a:b",
		] {
			assert!(parse(given).is_none(), "{given}");
		}
	}

	/// 増減のボタンで1分動かしても、刻みの次の値に進む。
	#[test]
	fn snaps_minutes() {
		assert_eq!(snap(30, 31, 15), 45);
		assert_eq!(snap(30, 29, 15), 15);
		assert_eq!(snap(0, 59, 15), 45);
		assert_eq!(snap(45, 46, 15), 0);
		assert_eq!(snap(30, 31, 1), 31);
		assert_eq!(snap(30, 45, 15), 45);
	}
}
