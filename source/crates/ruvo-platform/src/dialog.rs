//! OS の警告、選択、メニュー、日付と時刻の表示。

/// 表示の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
	/// 画面の中央の警告や確認。
	Alert,
	/// 画面の下から出る、操作の一覧。
	Sheet,
	/// 指定した位置から出るメニュー。
	Menu,
	/// 起点に付けた吹き出し。
	Popover,
	/// 日付の選択。答えの文字は `YYYY-MM-DD`。
	Date,
	/// 時刻の選択。答えの文字は `HH:MM`。
	Time,
	/// 年と月の選択。答えの文字は `YYYY-MM`。
	Month,
	/// 色の選択。最初の値は `input` の `value`。値も答えの文字も `#rrggbbaa`。
	Color,
}

/// ボタンの役割。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogRole {
	Normal,
	/// やめる。OS が決めた位置に置く。
	Cancel,
	/// 元に戻せない操作。
	Destructive,
}

/// ボタンかメニューの項目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogButton {
	pub label: String,
	pub role: DialogRole,
	pub disabled: bool,
	/// メニューの項目に、選択中の印を付ける。
	pub checked: bool,
	/// OS のメニューに渡す単色の SVG。未指定は空。
	pub icon: String,
	/// この項目の前から別のグループにする。
	pub separator_before: bool,
}

/// 警告の中の、1行の入力欄。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogInput {
	pub value: String,
	pub placeholder: String,
	/// 入力した文字を隠す。
	pub secure: bool,
}

/// 日付と時刻の選択の、最初の値と選べる範囲。協定世界時の 1970 年からの秒数で表す。
///
/// 端末の時差で日付がずれないように、ホストも協定世界時の暦で表示する。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogMoment {
	pub value: i64,
	pub min: Option<i64>,
	pub max: Option<i64>,
	/// 分の刻み。1 なら全部の分を選べる。
	pub step: u8,
}

/// 1日の秒数。
const DAY: i64 = 24 * 60 * 60;

/// 年、月、日から、1970 年 1 月 1 日からの日数を求める(グレゴリオ暦)。
const fn days(year: i64, month: i64, day: i64) -> i64 {
	// 3月から数えると、うるう日が年の最後になる。
	let year = if month <= 2 { year - 1 } else { year };
	let era = year.div_euclid(400);
	let of_era = year.rem_euclid(400);
	let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;

	era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// `YYYY-MM-DD` を秒数にする。暦にない日は `None`。
#[must_use]
pub fn parse_date(text: &str) -> Option<i64> {
	let mut parts = text.splitn(3, '-').map(|part| part.parse::<u16>().ok());
	let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);

	if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
		return None;
	}

	let seconds = days(year.into(), month.into(), day.into()) * DAY;

	// 2 月 30 日のような日は、次の月の日に変わるので分かる。
	(format_date(seconds) == format!("{year:04}-{month:02}-{day:02}")).then_some(seconds)
}

/// `YYYY-MM` を、その月の初日の秒数にする。
#[must_use]
pub fn parse_month(text: &str) -> Option<i64> {
	parse_date(&format!("{text}-01"))
}

/// 秒数を `YYYY-MM` にする。
#[must_use]
pub fn format_month(seconds: i64) -> String {
	let mut text = format_date(seconds);

	text.truncate(7);
	text
}

/// `HH:MM` を秒数にする。
#[must_use]
pub fn parse_time(text: &str) -> Option<i64> {
	let (hour, minute) = text.split_once(':')?;
	let (hour, minute) = (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?);

	(hour < 24 && minute < 60).then(|| i64::from(hour) * 3600 + i64::from(minute) * 60)
}

/// 秒数を `YYYY-MM-DD` にする。
#[must_use]
pub fn format_date(seconds: i64) -> String {
	let shifted = seconds.div_euclid(DAY) + 719_468;
	let era = shifted.div_euclid(146_097);
	let of_era = shifted.rem_euclid(146_097);
	let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
	let of_year = of_era - (365 * year + year / 4 - year / 100);
	let shifted_month = (5 * of_year + 2) / 153;
	let day = of_year - (153 * shifted_month + 2) / 5 + 1;
	let month = (shifted_month + 2) % 12 + 1;
	let year = year + era * 400 + i64::from(month <= 2);

	format!("{year:04}-{month:02}-{day:02}")
}

/// 秒数を `HH:MM` にする。日付の部分は使わない。
#[must_use]
pub fn format_time(seconds: i64) -> String {
	let minutes = seconds.rem_euclid(DAY) / 60;

	format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// `YYYY-MM-DDTHH:MM` を秒数にする。
#[must_use]
pub fn parse_datetime(text: &str) -> Option<i64> {
	let (date, time) = text.split_once('T')?;

	Some(parse_date(date)? + parse_time(time)?)
}

/// 秒数を `YYYY-MM-DDTHH:MM` にする。
#[must_use]
pub fn format_datetime(seconds: i64) -> String {
	format!("{}T{}", format_date(seconds), format_time(seconds))
}

/// 範囲から必要な行だけ作る数値の列。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WheelColumn {
	pub min: i32,
	pub max: i32,
	pub value: i32,
	pub prefix: String,
	pub suffix: String,
}

/// OS が起点のそばに置く面と、その中の選択肢。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopoverSpec {
	pub placement: String,
	pub arrow: bool,
	pub width: u16,
	pub padding: u16,
	pub row_height: u16,
	pub columns: Vec<WheelColumn>,
}

/// 表示の依頼。
#[derive(Clone, Debug, PartialEq)]
pub struct DialogRequest {
	/// 結果を返すときに付ける番号。
	pub id: u32,
	pub kind: DialogKind,
	/// 空なら出さない。
	pub title: String,
	pub message: String,
	pub buttons: Vec<DialogButton>,
	/// 外側を押すか戻る操作で閉じられるか。
	pub cancelable: bool,
	pub input: Option<DialogInput>,
	/// メニューを出す位置と、iPad で操作の一覧が指す位置。論理ピクセル。
	pub at: Option<[f32; 2]>,
	/// メニューのもとの要素の枠 `[x, y, 幅, 高さ]`。あれば、OS が位置を決める。
	pub anchor: Option<[f32; 4]>,
	/// 日付と時刻の選択の値。ほかの種類では使わない。
	pub moment: DialogMoment,
	pub popover: Option<PopoverSpec>,
}

impl DialogRequest {
	/// 選んだ日付か時刻を、答えの文字にする。
	#[must_use]
	pub fn moment_text(kind: DialogKind, seconds: i64) -> String {
		match kind {
			DialogKind::Time => format_time(seconds),
			DialogKind::Month => format_month(seconds),
			_ => format_date(seconds),
		}
	}
}

/// 利用者の答え。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogAnswer {
	/// 押したボタンの番号。選ばずに閉じたら None。
	pub button: Option<usize>,
	/// 入力欄の文字か、選んだ日付、時刻、色。どちらもなければ空。
	pub text: String,
}

/// ホストが OS の表示を使える種類。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogSupport {
	pub alert: bool,
	pub sheet: bool,
	pub menu: bool,
	pub popover: bool,
	pub date: bool,
	pub time: bool,
	pub month: bool,
	pub color: bool,
	/// 時刻の選択で、分の刻みを指定できる。
	pub steps: bool,
}

#[cfg(test)]
mod tests {
	use super::*;

	/// うるう日と 1970 年より前も、読んで書き戻すと同じになる。
	#[test]
	fn converts_dates() {
		assert_eq!(parse_date("1970-01-01"), Some(0));
		assert_eq!(parse_date("2026-12-27"), Some(1_798_329_600));

		for text in [
			"0001-01-01",
			"1899-12-31",
			"2000-02-29",
			"2024-02-29",
			"9999-12-31",
		] {
			assert_eq!(parse_date(text).map(format_date).as_deref(), Some(text));
		}

		for text in [
			"",
			"2026",
			"2026-02-29",
			"2026-13-01",
			"2026-04-31",
			"0000-01-01",
			"a-b-c",
		] {
			assert_eq!(parse_date(text), None, "{text}");
		}
	}

	/// 時刻は日付の部分を捨てる。
	#[test]
	fn converts_times() {
		assert_eq!(parse_time("09:05"), Some(9 * 3600 + 5 * 60));
		assert_eq!(format_time(DAY * 3 + 23 * 3600 + 59 * 60 + 59), "23:59");
		assert_eq!(parse_time("24:00"), None);
		assert_eq!(parse_time("9"), None);
	}

	/// 日付と時刻をつないだ形も、1970 年より前を含めて読んで書き戻せる。
	#[test]
	fn converts_datetimes() {
		for text in ["1969-12-31T23:59", "2024-02-29T00:00", "2026-12-27T09:05"] {
			assert_eq!(
				parse_datetime(text).map(format_datetime).as_deref(),
				Some(text)
			);
		}

		for text in ["2026-12-27", "2026-02-29T09:05", "2026-12-27T24:00", "T"] {
			assert_eq!(parse_datetime(text), None, "{text}");
		}
	}
}
