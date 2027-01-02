//! スイッチ、日付、色、入力欄などを、AppKit の部品で表示する。
//!
//! 値はアプリが持つ。部品が動いたら Engine に知らせ、次の一覧で届いた値に合わせ直す。
//! 読み上げは HostView が受け持つ。キーボードの入力は、文字か日付を入れる部品だけが自分で受ける。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
	NSApplication, NSBezelStyle, NSButton, NSCellImagePosition, NSColor, NSColorPanel,
	NSColorSpace, NSColorWell, NSComboBox, NSControl, NSControlSize, NSControlStateValueOff,
	NSControlStateValueOn, NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle, NSEventType,
	NSImage, NSLevelIndicator, NSLevelIndicatorStyle, NSMenuItem, NSPasteboard,
	NSPasteboardTypeString, NSPopUpButton, NSProgressIndicator, NSProgressIndicatorStyle,
	NSSearchField, NSSegmentDistribution, NSSegmentedControl, NSSlider, NSSliderType, NSStepper,
	NSSwitch, NSTextField, NSTextInputClient, NSTextView, NSView,
};
use objc2_foundation::{NSDate, NSNotification, NSPoint, NSRect, NSSize, NSString, NSTimeZone};
use ruvo_platform::{
	Color, Control, ControlEvent, ControlKind, ControlSupport, DialogKind, DialogRequest,
	parse_date, parse_time,
};

use super::view::HostView;

/// 大きいスピナーを使う、枠の辺の長さ。
const LARGE_SPINNER: f64 = 28.0;

/// 色の部品の大きさを AppKit が決めていないときの大きさ。
const COLOR_WELL: NSSize = NSSize::new(44.0, 24.0);

/// 日付と時刻のうち、選べる部分。
#[derive(Clone, Copy, PartialEq)]
enum Moment {
	Date,
	Time,
	Both,
}

/// 操作を知らせてきたきっかけ。
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Cause {
	/// 部品の action。入力欄では、決定のキーか消すボタン。
	Action,
	/// 入力欄の文字が変わった。
	Typing,
	/// 入力欄の候補を選んだ。
	Picked,
}

/// AppKit の部品。
enum Widget {
	Switch(Retained<NSSwitch>),
	/// チェックボックスとラジオボタン。
	Button(Retained<NSButton>),
	Slider(Retained<NSSlider>),
	Progress(Retained<NSProgressIndicator>),
	Spinner(Retained<NSProgressIndicator>),
	Segments(Retained<NSSegmentedControl>),
	Stepper(Retained<NSStepper>),
	Date(Retained<NSDatePicker>, Moment),
	Color(Retained<NSColorWell>),
	Select(Retained<NSPopUpButton>),
	/// 計器と星の評価。
	Level(Retained<NSLevelIndicator>),
	/// 割合を円で示す進行状況。
	Ring(Retained<NSProgressIndicator>),
	Push(Retained<NSButton>),
	Paste(Retained<NSButton>),
	Combo(Retained<NSComboBox>),
	Search(Retained<NSSearchField>),
}

/// 表示している部品と、最後に反映した値。
pub struct SystemControl {
	widget: Widget,
	last: Option<Control>,
	/// スライダーをつかんでいる間か。
	sliding: Cell<bool>,
}

/// このホストが OS の部品で見せる種類と大きさを返す。AppKit にないもの (ページの点、縦に回す選択、
/// 何日でも選べる暦、円形の計器) は載せない。
pub fn supported(mtm: MainThreadMarker) -> Vec<ControlSupport> {
	let entry = |kind, variant: &'static str, stretches: (bool, bool), options| {
		let natural =
			make(kind, variant, mtm).map_or(NSSize::ZERO, |widget| natural(widget.view()));

		ControlSupport {
			kind,
			variant,
			width: if stretches.0 {
				0.0
			} else {
				natural.width as f32
			},
			height: if stretches.1 {
				0.0
			} else {
				natural.height as f32
			},
			options,
		}
	};
	let fixed = (false, false);
	let wide = (true, false);
	let mut list = vec![
		entry(ControlKind::Switch, "", fixed, &[]),
		entry(ControlKind::Checkbox, "", fixed, &[]),
		entry(ControlKind::Radio, "", fixed, &[]),
		entry(ControlKind::Slider, "", wide, &["tint"]),
		entry(ControlKind::Slider, "vertical", (false, true), &["tint"]),
		entry(ControlKind::Slider, "circular", fixed, &[]),
		entry(ControlKind::Progress, "", wide, &["indeterminate"]),
		entry(ControlKind::Spinner, "", (true, true), &[]),
		entry(ControlKind::Ring, "", (true, true), &["indeterminate"]),
		entry(ControlKind::Segments, "", wide, &["tint"]),
		entry(ControlKind::Stepper, "", fixed, &[]),
		entry(ControlKind::Color, "", fixed, &["alpha"]),
		entry(ControlKind::Select, "", wide, &[]),
		entry(ControlKind::Gauge, "", wide, &["tint"]),
		entry(ControlKind::Gauge, "linear", wide, &["tint"]),
		entry(ControlKind::Rating, "", wide, &["tint"]),
		entry(ControlKind::Button, "", wide, &["tint"]),
		entry(ControlKind::Button, "bordered", wide, &["tint"]),
		entry(ControlKind::Button, "prominent", wide, &["tint"]),
		entry(ControlKind::Paste, "", fixed, &[]),
		entry(ControlKind::Combo, "", wide, &[]),
		entry(ControlKind::Search, "", wide, &[]),
	];

	for kind in [ControlKind::Date, ControlKind::Time, ControlKind::DateTime] {
		for variant in ["compact", "field", "graphical"] {
			list.push(entry(kind, variant, fixed, &[]));
		}
	}

	list
}

/// 部品が決めている大きさ。決めていない向きは 0。
fn natural(view: &NSView) -> NSSize {
	let size = view.intrinsicContentSize();

	// 決まった大きさを持つのに、答えない macOS がある。
	if size.width <= 0.0 && size.height <= 0.0 && view.downcast_ref::<NSColorWell>().is_some() {
		return COLOR_WELL;
	}

	NSSize::new(size.width.max(0.0), size.height.max(0.0))
}

/// 日付と時刻の部品を作る。端末の時差でずれないよう、協定世界時で表す。
fn date_picker(moment: Moment, variant: &str, mtm: MainThreadMarker) -> Retained<NSDatePicker> {
	let view = NSDatePicker::new(mtm);

	view.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
	view.setDatePickerElements(match moment {
		Moment::Date => NSDatePickerElementFlags::YearMonthDay,
		Moment::Time => NSDatePickerElementFlags::HourMinute,
		Moment::Both => NSDatePickerElementFlags(
			NSDatePickerElementFlags::YearMonthDay.0 | NSDatePickerElementFlags::HourMinute.0,
		),
	});
	view.setDatePickerStyle(if variant == "graphical" {
		NSDatePickerStyle::ClockAndCalendar
	} else {
		NSDatePickerStyle::TextFieldAndStepper
	});

	// 小さな欄は、押すと暦も出す。
	if variant == "compact" && moment != Moment::Time {
		view.setPresentsCalendarOverlay(true);
	}

	view
}

/// 透明度も選べる色の部品を作る。
pub(super) fn color_well(mtm: MainThreadMarker) -> Retained<NSColorWell> {
	let view = NSColorWell::new(mtm);

	// macOS 14 より前は、パネルの設定だけで決まる。
	if view.respondsToSelector(sel!(setSupportsAlpha:)) {
		view.setSupportsAlpha(true);
	}

	view
}

/// 文字の付いたボタンを作る。
fn push_button(title: &str, variant: &str, mtm: MainThreadMarker) -> Retained<NSButton> {
	// SAFETY: 相手も操作もまだ渡さない。
	let view = unsafe {
		NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm)
	};

	view.setBezelStyle(NSBezelStyle::Push);
	view.setBordered(!variant.is_empty());
	view
}

/// 部品を作る。AppKit にない種類なら None。
fn make(kind: ControlKind, variant: &str, mtm: MainThreadMarker) -> Option<Widget> {
	let empty = NSString::new();

	Some(match kind {
		ControlKind::Switch => Widget::Switch(NSSwitch::new(mtm)),
		// SAFETY: 相手も操作もまだ渡さない。
		ControlKind::Checkbox => Widget::Button(unsafe {
			NSButton::checkboxWithTitle_target_action(&empty, None, None, mtm)
		}),
		// SAFETY: 上と同じ。
		ControlKind::Radio => Widget::Button(unsafe {
			NSButton::radioButtonWithTitle_target_action(&empty, None, None, mtm)
		}),
		ControlKind::Slider => {
			let view = NSSlider::new(mtm);

			match variant {
				"" => {}
				"vertical" => view.setVertical(true),
				"circular" => view.setSliderType(NSSliderType::Circular),
				_ => return None,
			}

			Widget::Slider(view)
		}
		ControlKind::Progress | ControlKind::Spinner | ControlKind::Ring => {
			let view = NSProgressIndicator::new(mtm);

			view.setMinValue(0.0);
			view.setMaxValue(1.0);

			if kind == ControlKind::Spinner {
				view.setStyle(NSProgressIndicatorStyle::Spinning);
				view.setIndeterminate(true);
				Widget::Spinner(view)
			} else if kind == ControlKind::Ring {
				view.setStyle(NSProgressIndicatorStyle::Spinning);
				Widget::Ring(view)
			} else {
				Widget::Progress(view)
			}
		}
		ControlKind::Segments => {
			let view = NSSegmentedControl::new(mtm);

			view.setSegmentDistribution(NSSegmentDistribution::FillEqually);
			Widget::Segments(view)
		}
		ControlKind::Stepper => {
			let view = NSStepper::new(mtm);

			view.setValueWraps(false);
			Widget::Stepper(view)
		}
		ControlKind::Date => Widget::Date(date_picker(Moment::Date, variant, mtm), Moment::Date),
		ControlKind::Time => Widget::Date(date_picker(Moment::Time, variant, mtm), Moment::Time),
		ControlKind::DateTime => {
			Widget::Date(date_picker(Moment::Both, variant, mtm), Moment::Both)
		}
		ControlKind::Color => Widget::Color(color_well(mtm)),
		ControlKind::Select => {
			let view = NSPopUpButton::initWithFrame_pullsDown(
				NSPopUpButton::alloc(mtm),
				NSRect::ZERO,
				false,
			);

			view.setAutoenablesItems(false);
			Widget::Select(view)
		}
		ControlKind::Gauge => {
			if !matches!(variant, "" | "linear") {
				return None;
			}

			let view = NSLevelIndicator::new(mtm);

			view.setLevelIndicatorStyle(NSLevelIndicatorStyle::ContinuousCapacity);
			view.setMinValue(0.0);
			view.setMaxValue(1.0);
			Widget::Level(view)
		}
		ControlKind::Rating => {
			let view = NSLevelIndicator::new(mtm);

			view.setLevelIndicatorStyle(NSLevelIndicatorStyle::Rating);
			view.setMinValue(0.0);
			view.setEditable(true);
			Widget::Level(view)
		}
		ControlKind::Button => Widget::Push(push_button("", variant, mtm)),
		ControlKind::Paste => {
			let title = if super::prefers_japanese() {
				"ペースト"
			} else {
				"Paste"
			};
			let view = push_button(title, "bordered", mtm);
			let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
				&NSString::from_str("doc.on.clipboard"),
				None,
			);

			view.setImage(image.as_deref());
			view.setImagePosition(NSCellImagePosition::ImageLeading);
			Widget::Paste(view)
		}
		ControlKind::Combo => Widget::Combo(NSComboBox::new(mtm)),
		ControlKind::Search => {
			let view = NSSearchField::new(mtm);

			// 途中の文字は別に受け取り、action は決定と消すボタンだけにする。
			view.setSendsWholeSearchString(true);
			Widget::Search(view)
		}
		ControlKind::Pages | ControlKind::Wheel | ControlKind::Days | ControlKind::Sheet => {
			return None;
		}
	})
}

/// 色を `#rrggbbaa` にする。
pub(super) fn color_text(color: &NSColor) -> Option<String> {
	let color = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
	let part = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;

	Some(format!(
		"#{:02x}{:02x}{:02x}{:02x}",
		part(color.redComponent()),
		part(color.greenComponent()),
		part(color.blueComponent()),
		part(color.alphaComponent()),
	))
}

/// `#rrggbb` か `#rrggbbaa` を色にする。
pub(super) fn parse_color(text: &str) -> Option<Color> {
	let digits = text
		.strip_prefix('#')
		.filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
	let value = u32::from_str_radix(digits, 16).ok()?;
	let value = match digits.len() {
		6 => value << 8 | 0xff,
		8 => value,
		_ => return None,
	};
	let part = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;

	Some(Color {
		r: part(24),
		g: part(16),
		b: part(8),
		a: part(0),
	})
}

/// 文字の値を、協定世界時の秒数にする。空か、読めない値なら None。
fn seconds(moment: Moment, text: &str) -> Option<i64> {
	match moment {
		Moment::Date => parse_date(text),
		Moment::Time => parse_time(text),
		Moment::Both => {
			let (date, time) = text.split_once('T')?;

			Some(parse_date(date)? + parse_time(time)?)
		}
	}
}

/// 秒数を文字の値にする。
fn moment_text(moment: Moment, seconds: i64) -> String {
	let date = || DialogRequest::moment_text(DialogKind::Date, seconds);
	let time = || DialogRequest::moment_text(DialogKind::Time, seconds);

	match moment {
		Moment::Date => date(),
		Moment::Time => time(),
		Moment::Both => format!("{}T{}", date(), time()),
	}
}

/// 分の刻みに合わせる。AppKit は1分ずつ動かすので、動かした向きの次の刻みまで進める。
fn stepped(seconds: i64, before: Option<i64>, step: u8) -> i64 {
	let step = i64::from(step.max(1)) * 60;
	let down = seconds.div_euclid(step) * step;

	if down == seconds || before.is_none_or(|before| seconds < before) {
		down
	} else {
		down + step
	}
}

/// 端末の地域の今の時刻を、協定世界時の暦で同じ見た目になる秒数で返す。
fn local_now() -> i64 {
	let now = NSDate::now().timeIntervalSince1970() as i64;

	now + NSTimeZone::localTimeZone().secondsFromGMT() as i64
}

/// 日本語などの変換中か。
fn is_composing(field: &NSTextField) -> bool {
	field
		.currentEditor()
		.and_then(|editor| editor.downcast::<NSTextView>().ok())
		.is_some_and(|editor| editor.hasMarkedText())
}

/// 入力欄の文字と説明を合わせる。変換中の文字は書き直さない。
fn update_field(field: &NSTextField, control: &Control, last: Option<&Control>) {
	if last.is_none_or(|last| last.placeholder != control.placeholder) {
		field.setPlaceholderString(Some(&NSString::from_str(&control.placeholder)));
	}

	if !is_composing(field) && field.stringValue().to_string() != control.text {
		field.setStringValue(&NSString::from_str(&control.text));
	}
}

/// 進行状況の値を合わせ、終わりが分からない間は動かし続ける。
fn update_progress(view: &NSProgressIndicator, value: Option<f32>, first: bool) {
	let endless = value.is_none();

	if first || view.isIndeterminate() != endless {
		view.setIndeterminate(endless);

		// SAFETY: 引数は使われないので nil でよい。
		unsafe {
			if endless {
				view.startAnimation(None);
			} else {
				view.stopAnimation(None);
			}
		}
	}

	if let Some(value) = value
		&& view.doubleValue() != f64::from(value)
	{
		view.setDoubleValue(f64::from(value));
	}
}

/// 色を AppKit の色にする。
pub(super) fn ns_color(color: Option<Color>) -> Option<Retained<NSColor>> {
	color.map(|color| {
		NSColor::colorWithSRGBRed_green_blue_alpha(
			f64::from(color.r),
			f64::from(color.g),
			f64::from(color.b),
			f64::from(color.a),
		)
	})
}

impl Widget {
	/// 部品のビュー。
	fn view(&self) -> &NSView {
		match self {
			Self::Switch(view) => view,
			Self::Button(view) => view,
			Self::Slider(view) => view,
			Self::Progress(view) | Self::Spinner(view) | Self::Ring(view) => view,
			Self::Segments(view) => view,
			Self::Stepper(view) => view,
			Self::Date(view, _) => view,
			Self::Color(view) => view,
			Self::Select(view) => view,
			Self::Level(view) => view,
			Self::Push(view) | Self::Paste(view) => view,
			Self::Combo(view) => view,
			Self::Search(view) => view,
		}
	}

	/// 操作を受ける部品なら返す。
	fn control(&self) -> Option<&NSControl> {
		match self {
			Self::Switch(view) => Some(view),
			Self::Button(view) => Some(view),
			Self::Slider(view) => Some(view),
			Self::Segments(view) => Some(view),
			Self::Stepper(view) => Some(view),
			Self::Date(view, _) => Some(view),
			Self::Color(view) => Some(view),
			Self::Select(view) => Some(view),
			Self::Level(view) => Some(view),
			Self::Push(view) | Self::Paste(view) => Some(view),
			Self::Combo(view) => Some(view),
			Self::Search(view) => Some(view),
			Self::Progress(_) | Self::Spinner(_) | Self::Ring(_) => None,
		}
	}

	/// 文字を入れる欄なら返す。
	fn field(&self) -> Option<&NSTextField> {
		match self {
			Self::Combo(view) => Some(view),
			Self::Search(view) => Some(view),
			_ => None,
		}
	}
}

impl SystemControl {
	/// 部品を作り、操作を `owner` に知らせるようにする。AppKit にない種類なら None。
	pub fn create(owner: &HostView, kind: ControlKind, variant: &str) -> Option<Self> {
		let widget = make(kind, variant, owner.mtm())?;
		let types = matches!(
			widget,
			Widget::Date(..) | Widget::Combo(_) | Widget::Search(_)
		);

		if let Some(control) = widget.control() {
			// SAFETY: HostView は同じ形のメソッドを持つ。NSControl は相手を保持しないが、
			// 部品は HostView の中だけにあり、先に破棄される。
			unsafe {
				control.setTarget(Some(owner));
				control.setAction(Some(sel!(ruvoControlChanged:)));
			}
			control.setContinuous(true);
			control.setRefusesFirstResponder(!types);
		}

		if let Some(field) = widget.field() {
			// SAFETY: 代理は弱く参照され、必要なメソッドがあるかを調べてから呼ばれる。HostView は
			// controlTextDidChange: と comboBoxSelectionDidChange: を同じ形で持つ。
			let _: () = unsafe { msg_send![field, setDelegate: owner] };
		}

		if matches!(widget, Widget::Color(_)) {
			NSColorPanel::sharedColorPanel(owner.mtm()).setShowsAlpha(true);
		}

		// SAFETY: NSAccessibility の公開されたプロパティで、真偽値だけを渡す。
		let _: () = unsafe { msg_send![widget.view(), setAccessibilityElement: false] };

		Some(Self {
			widget,
			last: None,
			sliding: Cell::new(false),
		})
	}

	/// 部品のビュー。
	pub fn view(&self) -> &NSView {
		self.widget.view()
	}

	/// 種類か見せ方が変わり、作り直すか。
	pub fn is_other(&self, control: &Control) -> bool {
		(self.last.as_ref())
			.is_some_and(|last| last.kind != control.kind || last.variant != control.variant)
	}

	/// 画面から外す前に、共用のパネルとのつながりを切る。
	pub fn close(&self) {
		if let Widget::Color(view) = &self.widget {
			view.deactivate();
		}
	}

	/// 操作を知らせてきた相手が、この部品か。
	pub fn is(&self, sender: &AnyObject) -> bool {
		let view: &AnyObject = self.view();

		std::ptr::eq(view, sender)
	}

	/// 値と見た目を合わせる。前と同じでも、利用者が動かした後は値がずれているので確かめる。
	pub fn update(&mut self, control: &Control) {
		let first = self.last.is_none();
		let last = self.last.as_ref();
		let state = if control.is_on() {
			NSControlStateValueOn
		} else {
			NSControlStateValueOff
		};
		let value = f64::from(control.value.unwrap_or_default());

		// 使えない部品は AppKit が薄く描くので、Ruvo の薄さを重ねない。
		self.view().setAlphaValue(if control.disabled {
			1.0
		} else {
			f64::from(control.opacity)
		});

		if let Some(target) = self.widget.control()
			&& target.isEnabled() == control.disabled
		{
			target.setEnabled(!control.disabled);
		}

		match &self.widget {
			Widget::Switch(view) => {
				if view.state() != state {
					if first {
						view.setState(state);
					} else {
						// SAFETY: animator は同じメソッドを受ける代理を返し、動きを付けて反映する。
						unsafe {
							let animated: Retained<NSSwitch> = msg_send![view, animator];

							animated.setState(state);
						}
					}
				}
			}
			Widget::Button(view) => {
				if view.state() != state {
					view.setState(state);
				}
			}
			Widget::Slider(view) => {
				if last.is_none_or(|last| last.tint != control.tint) {
					view.setTrackFillColor(ns_color(control.tint).as_deref());
				}

				// つかんでいる間は、刻みに丸めた値で引き戻さない。
				if !self.sliding.get() && view.doubleValue() != value {
					view.setDoubleValue(value);
				}
			}
			Widget::Progress(view) | Widget::Ring(view) => {
				update_progress(view, control.value, first);
			}
			Widget::Spinner(view) => {
				if first {
					// SAFETY: 引数は使われないので nil でよい。
					unsafe { view.startAnimation(None) };
				}
			}
			Widget::Segments(view) => {
				if last.is_none_or(|last| last.items != control.items) {
					view.setSegmentCount(control.items.len() as isize);

					for (at, label) in control.items.iter().enumerate() {
						view.setLabel_forSegment(&NSString::from_str(label), at as isize);
					}
				}

				if last.is_none_or(|last| last.tint != control.tint) {
					view.setSelectedSegmentBezelColor(ns_color(control.tint).as_deref());
				}

				let index = control.value.map_or(-1, |value| value as isize);

				if view.selectedSegment() != index {
					view.setSelectedSegment(index);
				}
			}
			Widget::Stepper(view) => {
				// 押した向きだけを知らせるため、部品の値はいつも 0 に戻す。
				view.setMinValue(if control.at_min { 0.0 } else { -1.0 });
				view.setMaxValue(if control.at_max { 0.0 } else { 1.0 });
				view.setDoubleValue(0.0);
			}
			Widget::Date(view, moment) => {
				let date = |seconds: i64| NSDate::dateWithTimeIntervalSince1970(seconds as f64);
				let own = view.dateValue().timeIntervalSince1970() as i64;
				let target = seconds(*moment, &control.text);

				if last.is_none_or(|last| last.min != control.min || last.max != control.max) {
					view.setMinDate(seconds(*moment, &control.min).map(date).as_deref());
					view.setMaxDate(seconds(*moment, &control.max).map(date).as_deref());
				}

				// 値がない間は今を見せる。部品は、日付のない状態を表せない。
				if let Some(target) = target.or_else(|| first.then(local_now))
					&& moment_text(*moment, target) != moment_text(*moment, own)
				{
					view.setDateValue(&date(target));
				} else if first {
					// 秒と、使わない日付の部分をそろえる。
					view.setDateValue(&date(target.unwrap_or_else(local_now)));
				}
			}
			Widget::Color(view) => {
				let own = color_text(&view.color());

				if let Some(color) = ns_color(parse_color(&control.text))
					&& color_text(&color) != own
				{
					view.setColor(&color);
				}
			}
			Widget::Select(view) => {
				if last.is_none_or(|last| last.items != control.items) {
					view.removeAllItems();

					// 同じ文字の候補も残すため、題名での追加は使わない。
					if let Some(menu) = view.menu() {
						for label in &control.items {
							let item = NSMenuItem::new(view.mtm());

							item.setTitle(&NSString::from_str(label));
							menu.addItem(&item);
						}
					}
				}

				let index = control.value.map_or(-1, |value| value as isize);

				if view.indexOfSelectedItem() != index {
					view.selectItemAtIndex(index);
				}
			}
			Widget::Level(view) => {
				if control.kind == ControlKind::Rating {
					view.setMaxValue(control.items.len() as f64);
				}

				if last.is_none_or(|last| last.tint != control.tint)
					&& let Some(color) = ns_color(control.tint)
				{
					view.setFillColor(Some(&color));
				}

				if view.doubleValue() != value {
					view.setDoubleValue(value);
				}
			}
			Widget::Push(view) => {
				let title = control.items.first().map_or("", String::as_str);

				if last.is_none_or(|last| last.items != control.items) {
					view.setTitle(&NSString::from_str(title));
				}

				if last.is_none_or(|last| last.tint != control.tint) {
					let color = ns_color(control.tint);

					if control.variant == "prominent" {
						let accent = color.unwrap_or_else(NSColor::controlAccentColor);

						view.setBezelColor(Some(&accent));
					} else {
						view.setContentTintColor(color.as_deref());
					}
				}
			}
			Widget::Paste(_) => {}
			Widget::Combo(view) => {
				if last.is_none_or(|last| last.items != control.items) {
					view.removeAllItems();

					for label in &control.items {
						// SAFETY: 候補には NSString だけを入れる。
						unsafe { view.addItemWithObjectValue(&NSString::from_str(label)) };
					}
				}

				update_field(view, control, last);
			}
			Widget::Search(view) => update_field(view, control, last),
		}

		self.last = Some(control.clone());
	}

	/// 切り抜きのビューの中の `frame` に置く。大きさの決まった部品は中央に置く。
	pub fn place(&self, frame: NSRect) {
		if let Widget::Spinner(view) | Widget::Ring(view) = &self.widget {
			let large = frame.size.width.min(frame.size.height) >= LARGE_SPINNER;

			view.setControlSize(if large {
				NSControlSize::Regular
			} else {
				NSControlSize::Small
			});
		}

		let natural = natural(self.view());
		let fixed = |own: f64, given: f64| if own > 0.0 { own } else { given };
		let variant = self.last.as_ref().map_or("", |last| &last.variant);
		let size = match &self.widget {
			Widget::Slider(_) if variant == "vertical" => {
				NSSize::new(fixed(natural.width, frame.size.width), frame.size.height)
			}
			Widget::Switch(_)
			| Widget::Button(_)
			| Widget::Stepper(_)
			| Widget::Spinner(_)
			| Widget::Ring(_)
			| Widget::Date(..) => NSSize::new(
				fixed(natural.width, frame.size.width),
				fixed(natural.height, frame.size.height),
			),
			Widget::Slider(_) if variant == "circular" => NSSize::new(
				fixed(natural.width, frame.size.width),
				fixed(natural.height, frame.size.height),
			),
			// 枠の大きさに合わせて伸びる見た目を持つ。
			Widget::Color(_) => frame.size,
			// 星は決まった大きさで描かれるので、枠の中央に置く。
			Widget::Level(view) if view.levelIndicatorStyle() == NSLevelIndicatorStyle::Rating => {
				NSSize::new(
					fixed(natural.width, frame.size.width).min(frame.size.width),
					fixed(natural.height, frame.size.height),
				)
			}
			Widget::Slider(_)
			| Widget::Progress(_)
			| Widget::Segments(_)
			| Widget::Select(_)
			| Widget::Level(_)
			| Widget::Push(_)
			| Widget::Paste(_)
			| Widget::Combo(_)
			| Widget::Search(_) => NSSize::new(frame.size.width, fixed(natural.height, frame.size.height)),
		};

		self.view().setFrame(NSRect::new(
			NSPoint::new(
				frame.origin.x + (frame.size.width - size.width) / 2.0,
				frame.origin.y + (frame.size.height - size.height) / 2.0,
			),
			size,
		));
	}

	/// 利用者の操作を、Engine に渡す順に並べて返す。
	pub(super) fn moved(&self, cause: Cause, mtm: MainThreadMarker) -> Vec<ControlEvent> {
		if let Some(events) = self.text_moved(cause, mtm) {
			return events;
		}

		let value = match &self.widget {
			Widget::Switch(view) => f64::from(u8::from(view.state() == NSControlStateValueOn)),
			Widget::Button(view) => f64::from(u8::from(view.state() == NSControlStateValueOn)),
			Widget::Slider(view) => view.doubleValue(),
			Widget::Segments(view) => view.selectedSegment() as f64,
			Widget::Stepper(view) => {
				let by = view.doubleValue();

				view.setDoubleValue(0.0);
				by
			}
			Widget::Select(view) => view.indexOfSelectedItem() as f64,
			Widget::Level(view) => view.doubleValue(),
			Widget::Push(_) => 1.0,
			_ => return Vec::new(),
		};
		let change = ControlEvent::Change(value as f32);

		if !matches!(self.widget, Widget::Slider(_)) {
			return vec![change];
		}

		// NSSlider は始めと終わりを分けて知らせないので、処理中のマウスの操作で見分ける。
		let held = NSApplication::sharedApplication(mtm)
			.currentEvent()
			.is_some_and(|event| {
				let kind = event.r#type();

				kind == NSEventType::LeftMouseDown || kind == NSEventType::LeftMouseDragged
			});
		let mut events = Vec::new();

		if !self.sliding.replace(held) {
			events.push(ControlEvent::Start);
		}

		events.push(change);

		if !held {
			events.push(ControlEvent::End);
		}

		events
	}
}

impl SystemControl {
	/// 文字で値を表す部品の操作を返す。ほかの部品なら None。
	fn text_moved(&self, cause: Cause, mtm: MainThreadMarker) -> Option<Vec<ControlEvent>> {
		match &self.widget {
			Widget::Date(view, moment) => {
				let last = self.last.as_ref();
				let before = last.and_then(|last| seconds(*moment, &last.text));
				let step = last.map_or(1, |last| last.step);
				let mut now = view.dateValue().timeIntervalSince1970() as i64;

				if *moment != Moment::Date {
					now = stepped(now, before, step);
				}

				Some(vec![ControlEvent::Text(moment_text(*moment, now))])
			}
			Widget::Color(view) => Some(
				color_text(&view.color())
					.map(ControlEvent::Text)
					.into_iter()
					.collect(),
			),
			Widget::Paste(_) => {
				// SAFETY: AppKit が用意する定数で、変更されない。
				let kind = unsafe { NSPasteboardTypeString };
				let text = NSPasteboard::generalPasteboard().stringForType(kind);

				Some(
					text.map(|text| ControlEvent::Text(text.to_string()))
						.into_iter()
						.collect(),
				)
			}
			Widget::Combo(_) | Widget::Search(_) => {
				let field = self.widget.field()?;

				if is_composing(field) {
					return Some(Vec::new());
				}

				let picked = match (&self.widget, cause) {
					// 選んだ知らせは、欄の文字が変わるより先に届く。
					(Widget::Combo(view), Cause::Picked) => view
						.objectValueOfSelectedItem()
						.and_then(|value| value.downcast::<NSString>().ok()),
					_ => None,
				};
				let text = picked.unwrap_or_else(|| field.stringValue());
				let mut events = vec![ControlEvent::Text(text.to_string())];
				let by_key = NSApplication::sharedApplication(mtm)
					.currentEvent()
					.is_some_and(|event| event.r#type() == NSEventType::KeyDown);

				// 消すボタンや候補を押しただけでは、決定にしない。
				if cause == Cause::Action && by_key {
					events.push(ControlEvent::End);
				}

				Some(events)
			}
			_ => None,
		}
	}
}

impl HostView {
	/// 入力欄の文字か、選んだ候補の変化を Engine に知らせる。
	pub(super) fn field_changed(&self, notification: &NSNotification, cause: Cause) {
		if let Some(sender) = notification.object() {
			self.control_moved(&sender, cause);
		}
	}

	/// 動いた部品を探し、要素の番号と値を Engine に知らせる。
	pub(super) fn control_moved(&self, sender: &AnyObject, cause: Cause) {
		// 部品を外す途中の知らせは、もう使わない値なので捨てる。
		let Ok(views) = self.ivars().overlays.try_borrow() else {
			return;
		};
		let found = views.find_control(sender, cause, self.mtm());

		drop(views);

		let Some((node, events)) = found else {
			return;
		};

		self.drive(move |host| {
			for event in events {
				host.engine.control_event(node, event);
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 日付と時刻は、読んで書き戻すと同じになる。
	#[test]
	fn converts_moments() {
		for (moment, text) in [
			(Moment::Date, "2026-12-27"),
			(Moment::Time, "09:05"),
			(Moment::Both, "2026-12-27T23:59"),
		] {
			let seconds = seconds(moment, text).unwrap();

			assert_eq!(moment_text(moment, seconds), text);
		}

		assert_eq!(seconds(Moment::Both, "2026-12-27"), None);
		assert_eq!(seconds(Moment::Date, ""), None);
	}

	/// 1分動かすと、動かした向きの次の刻みに合う。
	#[test]
	fn steps_minutes() {
		let at = |text| parse_time(text).unwrap();
		let after = |text, before| stepped(at(text), Some(at(before)), 15);

		assert_eq!(after("10:01", "10:00"), at("10:15"));
		assert_eq!(after("10:14", "10:15"), at("10:00"));
		assert_eq!(after("10:30", "10:15"), at("10:30"));
		assert_eq!(stepped(at("10:07"), None, 1), at("10:07"));
	}

	/// 透明度の有無のどちらも読み、ほかの形は断る。
	#[test]
	fn reads_colors() {
		assert_eq!(parse_color("#ff000080").map(|color| color.r), Some(1.0));
		assert_eq!(parse_color("#00ff00").map(|color| color.a), Some(1.0));
		assert_eq!(parse_color("#0f0"), None);
		assert_eq!(parse_color("red"), None);
	}
}
