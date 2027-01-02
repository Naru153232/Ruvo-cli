//! 日を何日でも選べる暦。iOS 16 以降の UICalendarView を使う。

use std::cell::RefCell;
use std::collections::BTreeSet;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::CGSize;
use objc2_foundation::{
	NSArray, NSCalendar, NSCalendarIdentifierGregorian, NSDate, NSDateComponents, NSDateInterval,
	NSLocale, NSObject, NSObjectProtocol, NSTimeZone,
};
use objc2_ui_kit::{
	UICalendarSelectionMultiDate, UICalendarSelectionMultiDateDelegate, UICalendarView, UIView,
};
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport, parse_date};
use ruvo_shell_ios::values::{Day, format_days, parse_days};

use super::{Change, Moment, Part, measured};
use crate::ios::controller::RootController;

/// 1日の秒数。
const DAY: f64 = 24.0 * 60.0 * 60.0;

/// 選んだ日の届け先。
struct Ivars {
	controller: Weak<RootController>,
	view: Weak<UICalendarView>,
	/// 最後に利用者が選び終えた日。
	chosen: RefCell<BTreeSet<Day>>,
}

ruvo_host_apple::guarded_class!(
	/// 日を選んだか外したかを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	struct DaysDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for DaysDelegate {}

	// SAFETY: 引数の型は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UICalendarSelectionMultiDateDelegate for DaysDelegate {
		/// 日を選んだ。
		#[unsafe(method(multiDateSelection:didSelectDate:))]
		fn selected(&self, selection: &UICalendarSelectionMultiDate, date: &NSDateComponents) {
			let mut days = read(selection);

			days.insert(day(date));
			self.report(days);
		}

		/// 日を外した。
		#[unsafe(method(multiDateSelection:didDeselectDate:))]
		fn deselected(&self, selection: &UICalendarSelectionMultiDate, date: &NSDateComponents) {
			let mut days = read(selection);

			days.remove(&day(date));
			self.report(days);
		}
	}
);

impl DaysDelegate {
	/// 選ばれている日を控えて、動いたことを知らせる。
	fn report(&self, days: BTreeSet<Day>) {
		let ivars = self.ivars();

		*ivars.chosen.borrow_mut() = days;

		if let Some((controller, view)) = ivars.controller.load().zip(ivars.view.load()) {
			controller.control_moved(&view, Moment::Changed);
		}
	}
}

/// 年、月、日を取り出す。暦は西暦に固定している。
fn day(date: &NSDateComponents) -> Day {
	(date.year(), date.month(), date.day())
}

/// 部品が見せている日を読む。
fn read(selection: &UICalendarSelectionMultiDate) -> BTreeSet<Day> {
	selection
		.selectedDates()
		.iter()
		.map(|date| day(&date))
		.collect()
}

/// 西暦で協定世界時の暦。月の名前と週の始まりは、端末の設定に合わせる。
fn gregorian() -> Option<Retained<NSCalendar>> {
	// SAFETY: Foundation が用意し、変更されない定数。
	let calendar = NSCalendar::calendarWithIdentifier(unsafe { NSCalendarIdentifierGregorian })?;

	calendar.setLocale(Some(&NSLocale::currentLocale()));
	calendar.setTimeZone(&NSTimeZone::timeZoneForSecondsFromGMT(0));
	Some(calendar)
}

/// 標準の大きさを返す。iOS 15 では None。
pub fn supported(mtm: MainThreadMarker) -> Option<ControlSupport> {
	AnyClass::get(c"UICalendarView")?;
	AnyClass::get(c"UICalendarSelectionMultiDate")?;

	let size = measured(&UICalendarView::new(mtm), 320.0, CGSize::new(320.0, 400.0));

	Some(ControlSupport {
		kind: ControlKind::Days,
		variant: "",
		// 暦は要素の幅に広げる。0 は幅を指定しない。
		width: 0.0,
		height: size.height as f32,
		options: &["tint"],
	})
}

/// 暦と、選んだ日を持つもの。届け先は弱く参照されるので、一緒に持つ。
pub struct Days {
	view: Retained<UICalendarView>,
	selection: Retained<UICalendarSelectionMultiDate>,
	delegate: Retained<DaysDelegate>,
	calendar: Retained<NSCalendar>,
}

impl Days {
	/// 暦を作る。iOS 15 では None。
	pub fn new(owner: &RootController) -> Option<Self> {
		AnyClass::get(c"UICalendarView")?;
		AnyClass::get(c"UICalendarSelectionMultiDate")?;

		let mtm = owner.mtm();
		let calendar = gregorian()?;
		let view = UICalendarView::new(mtm);

		view.setCalendar(&calendar);
		view.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));

		let delegate = DaysDelegate::alloc(mtm).set_ivars(Ivars {
			controller: Weak::from_retained(&owner.retain()),
			view: Weak::from_retained(&view),
			chosen: RefCell::default(),
		});
		// SAFETY: NSObject の init の形と一致する。
		let delegate: Retained<DaysDelegate> = unsafe { msg_send![super(delegate), init] };
		let selection = UICalendarSelectionMultiDate::initWithDelegate(
			UICalendarSelectionMultiDate::alloc(mtm),
			Some(ProtocolObject::from_ref(&*delegate)),
		);

		view.setSelectionBehavior(Some(&selection));

		Some(Self {
			view,
			selection,
			delegate,
			calendar,
		})
	}

	/// 選べる範囲を合わせる。範囲の外の日を選んだままにすると例外になるので、先に外す。
	fn limit(&self, control: &Control) {
		self.selection.setSelectedDates(&NSArray::new());

		let date = |seconds: f64| NSDate::dateWithTimeIntervalSince1970(seconds);
		let start = parse_date(&control.min).map(|seconds| seconds as f64);
		// 最後の日の終わりまでを選べるようにする。
		let end = parse_date(&control.max).map(|seconds| seconds as f64 + DAY - 1.0);
		let start = start.map_or_else(NSDate::distantPast, date);
		let end = end.map_or_else(NSDate::distantFuture, date);

		// 終わりが始まりより前の期間を作ると、例外になる。
		if start.timeIntervalSince1970() <= end.timeIntervalSince1970() {
			self.view
				.setAvailableDateRange(&NSDateInterval::initWithStartDate_endDate(
					NSDateInterval::alloc(),
					&start,
					&end,
				));
		}
	}

	/// 年、月、日を UIKit に渡す形にする。
	fn components(&self, (year, month, day): Day) -> Retained<NSDateComponents> {
		let date = NSDateComponents::new();

		date.setCalendar(Some(&self.calendar));
		date.setYear(year);
		date.setMonth(month);
		date.setDay(day);
		date
	}
}

impl Part for Days {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 範囲と、選んだ日を合わせる。
	fn update(&self, control: &Control, change: Change<'_>) {
		if !change.sync {
			return;
		}

		let is_limited = !(control.min.is_empty() && control.max.is_empty());

		if change.last.map_or(is_limited, |last| {
			(&last.min, &last.max) != (&control.min, &control.max)
		}) {
			self.limit(control);
		}

		let days = parse_days(&control.text, &control.min, &control.max);

		if read(&self.selection) == days {
			return;
		}

		let dates: Vec<_> = days.iter().map(|day| self.components(*day)).collect();

		self.selection.setSelectedDates_animated(
			&NSArray::from_retained_slice(&dates),
			change.last.is_some(),
		);

		// 最初は、選んである最も早い日の月を見せる。
		if change.last.is_none()
			&& let Some(first) = dates.first()
		{
			self.view.setVisibleDateComponents(first);
		}
	}

	/// 選ばれている日を、コンマで並べて返す。
	fn event(&self) -> Option<ControlEvent> {
		Some(ControlEvent::Text(format_days(
			&self.delegate.ivars().chosen.borrow(),
		)))
	}
}
