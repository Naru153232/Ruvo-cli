//! 画面に埋め込む日付と時刻。
//!
//! 端末の時差で日付がずれないよう、協定世界時の暦で表す。

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSDate, NSTimeZone};
use objc2_ui_kit::{UIControlEvents, UIDatePicker, UIDatePickerMode, UIDatePickerStyle, UIView};
use ruvo_platform::{
	Control, ControlEvent, ControlKind, ControlSupport, format_date, format_datetime, format_time,
	parse_date, parse_datetime, parse_time,
};

use super::{Change, Part, listen, measured};
use crate::ios::controller::RootController;

/// 小さく見せる形の幅の余裕。月の名前などの長さが、測った日と違っても収める。
const SLACK: f64 = 12.0;

/// 日付か時刻の部品。
pub struct Moments {
	view: Retained<UIDatePicker>,
	kind: ControlKind,
}

/// 種類に合う項目。
fn mode(kind: ControlKind) -> UIDatePickerMode {
	match kind {
		ControlKind::Date => UIDatePickerMode::Date,
		ControlKind::Time => UIDatePickerMode::Time,
		_ => UIDatePickerMode::DateAndTime,
	}
}

/// 見せ方の名前に合う形。空は `compact` と同じ。知らない名前は None。
fn style(variant: &str) -> Option<UIDatePickerStyle> {
	match variant {
		"" | "compact" => Some(UIDatePickerStyle::Compact),
		"graphical" => Some(UIDatePickerStyle::Inline),
		"wheel" => Some(UIDatePickerStyle::Wheels),
		_ => None,
	}
}

/// 文字の値を協定世界時の秒数にする。
fn seconds(kind: ControlKind, text: &str) -> Option<i64> {
	match kind {
		ControlKind::Date => parse_date(text),
		ControlKind::Time => parse_time(text),
		_ => parse_datetime(text),
	}
}

/// 秒数を文字の値と同じ形にする。
fn text(kind: ControlKind, seconds: i64) -> String {
	match kind {
		ControlKind::Date => format_date(seconds),
		ControlKind::Time => format_time(seconds),
		_ => format_datetime(seconds),
	}
}

/// 秒数から日付を作る。
fn date(seconds: i64) -> Retained<NSDate> {
	NSDate::dateWithTimeIntervalSince1970(seconds as f64)
}

/// 値がないときに見せる、端末の時計での今。協定世界時の暦で同じ数字になるようにずらす。
fn now(kind: ControlKind) -> i64 {
	let offset = NSTimeZone::localTimeZone().secondsFromGMT() as i64;
	let seconds = NSDate::now().timeIntervalSince1970() as i64 + offset;

	// 時刻だけのときは、範囲と同じ 1970 年 1 月 1 日にそろえる。
	if kind == ControlKind::Time {
		seconds.rem_euclid(24 * 60 * 60)
	} else {
		seconds
	}
}

/// 種類と見せ方ごとの大きさを返す。部品を作るのは重いので、一つを使い回す。
pub fn supported(mtm: MainThreadMarker) -> Vec<ControlSupport> {
	let kinds = [ControlKind::Date, ControlKind::Time, ControlKind::DateTime];
	let view = UIDatePicker::new(mtm);
	let mut list = Vec::with_capacity(kinds.len() * 3);

	view.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));

	for (variant, style) in [
		("compact", UIDatePickerStyle::Compact),
		("graphical", UIDatePickerStyle::Inline),
		("wheel", UIDatePickerStyle::Wheels),
	] {
		for kind in kinds {
			view.setDatePickerMode(mode(kind));
			view.setPreferredDatePickerStyle(style);

			let (other, slack) = match (variant, kind) {
				("compact", ControlKind::Time) => (CGSize::new(90.0, 35.0), SLACK),
				("compact", ControlKind::Date) => (CGSize::new(130.0, 35.0), SLACK),
				("compact", _) => (CGSize::new(220.0, 35.0), SLACK),
				("graphical", ControlKind::Time) => (CGSize::new(90.0, 52.0), SLACK),
				("graphical", _) => (CGSize::new(320.0, 380.0), 0.0),
				_ => (CGSize::new(320.0, 216.0), 0.0),
			};
			let size = measured(&view, 0.0, other);
			// 暦と輪は要素の幅に広げ、UIKit に中の寄せ方を任せる。0 は幅を指定しない。
			let fills = variant == "wheel" || (variant == "graphical" && kind != ControlKind::Time);
			let width = if fills { 0.0 } else { size.width + slack };

			list.push(ControlSupport {
				kind,
				variant,
				width: width as f32,
				height: size.height as f32,
				// 輪の文字の色を変える API はない。
				options: if variant == "wheel" { &[] } else { &["tint"] },
			});
		}
	}

	list
}

impl Moments {
	/// 部品を作る。知らない見せ方なら None。
	pub fn new(owner: &RootController, kind: ControlKind, variant: &str) -> Option<Self> {
		let style = style(variant)?;
		let view = UIDatePicker::new(owner.mtm());

		view.setDatePickerMode(mode(kind));
		view.setPreferredDatePickerStyle(style);
		view.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
		listen(
			&view,
			owner,
			sel!(ruvoControlChanged:),
			UIControlEvents::ValueChanged,
		);

		Some(Self { view, kind })
	}

	/// 部品が見せている値を、文字の値と同じ形で返す。
	fn text(&self) -> String {
		let seconds = self.view.date().timeIntervalSince1970().floor() as i64;

		text(self.kind, seconds)
	}
}

impl Part for Moments {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 範囲、刻み、値を合わせる。
	fn update(&self, control: &Control, change: Change<'_>) {
		if !change.sync {
			return;
		}

		let limits = |control: &Control| (control.min.clone(), control.max.clone(), control.step);

		if change
			.last
			.is_none_or(|last| limits(last) != limits(control))
		{
			let limit = |text: &str| seconds(self.kind, text).map(date);
			// 60 を割り切る 30 以下の刻みだけを使える。
			let step = control.step.clamp(1, 30);

			self.view.setMinimumDate(limit(&control.min).as_deref());
			self.view.setMaximumDate(limit(&control.max).as_deref());
			self.view
				.setMinuteInterval(if 60 % step == 0 { step.into() } else { 1 });
		}

		// 値がないまま選ばれて、アプリが受け取らなければ、今に戻る。
		let value = seconds(self.kind, &control.text).unwrap_or_else(|| now(self.kind));

		if self.text() != text(self.kind, value) {
			self.view
				.setDate_animated(&date(value), change.last.is_some());
		}
	}

	/// 選んだ日付か時刻を返す。
	fn event(&self) -> Option<ControlEvent> {
		Some(ControlEvent::Text(self.text()))
	}
}
