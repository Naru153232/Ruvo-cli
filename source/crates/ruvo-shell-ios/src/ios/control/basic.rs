//! スイッチ、スライダー、進行状況、スピナー、選択肢、増減、ページの部品。

use objc2::rc::Retained;
use objc2::{MainThreadMarker, sel};
use objc2_core_foundation::{CGAffineTransform, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
	UIActivityIndicatorView, UIActivityIndicatorViewStyle, UIColor, UIControl, UIControlEvents,
	UIPageControl, UIProgressView, UISegmentedControl, UISlider, UIStepper, UISwitch, UIView,
};
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport};

use super::color::ui_color;
use super::segments::Segments;
use super::slider::watch_taps;
use super::{Change, Part, listen};
use crate::ios::controller::RootController;

/// 大きいスピナーを使う、枠の辺の長さ。
const LARGE_SPINNER: f64 = 30.0;

/// 値を数で表す部品と、値を見せるだけの部品。
pub enum Basic {
	Switch(Retained<UISwitch>),
	Slider(Retained<UISlider>),
	Progress(Retained<UIProgressView>),
	Spinner(Retained<UIActivityIndicatorView>),
	Segments(Retained<UISegmentedControl>),
	Stepper(Retained<UIStepper>),
	Pages(Retained<UIPageControl>),
}

/// スイッチが実際に描く大きさを返す。
///
/// iOS 26 は `intrinsicContentSize` が実際の幅より小さく、その幅の枠に置くと右端が切れる。
fn switch_size(view: &UIView) -> CGSize {
	let natural = view.intrinsicContentSize();
	let drawn = view.bounds().size;

	CGSize::new(
		natural.width.max(drawn.width),
		natural.height.max(drawn.height),
	)
}

/// 種類と標準の大きさを返す。
pub fn supported(mtm: MainThreadMarker) -> Vec<ControlSupport> {
	let height = |view: &UIView| view.intrinsicContentSize().height as f32;
	let entry = |kind, width, height, options| ControlSupport {
		kind,
		variant: "",
		width,
		height,
		options,
	};
	// iOS の版で大きさが違うので、実物に尋ねる。
	let switch = switch_size(&UISwitch::new(mtm));
	let stepper = UIStepper::new(mtm).intrinsicContentSize();

	vec![
		entry(
			ControlKind::Switch,
			switch.width as f32,
			switch.height as f32,
			&["tint", "track", "thumb"],
		),
		entry(
			ControlKind::Slider,
			0.0,
			height(&UISlider::new(mtm)).max(30.0),
			&["tint", "track", "thumb"],
		),
		entry(ControlKind::Progress, 0.0, 8.0, &["tint", "track"]),
		entry(ControlKind::Spinner, 0.0, 0.0, &["tint"]),
		entry(
			ControlKind::Segments,
			0.0,
			height(&UISegmentedControl::new(mtm)).max(28.0),
			&["tint"],
		),
		entry(
			ControlKind::Stepper,
			stepper.width as f32,
			stepper.height as f32,
			&[],
		),
		entry(ControlKind::Pages, 0.0, 26.0, &["tint", "track"]),
	]
}

impl Basic {
	/// 部品を作る。ほかの種類なら None。
	pub fn create(
		owner: &RootController,
		kind: ControlKind,
		mtm: MainThreadMarker,
	) -> Option<Self> {
		let this = match kind {
			ControlKind::Switch => Self::Switch(UISwitch::new(mtm)),
			ControlKind::Slider => Self::Slider(UISlider::new(mtm)),
			ControlKind::Progress => Self::Progress(UIProgressView::new(mtm)),
			ControlKind::Spinner => Self::Spinner(UIActivityIndicatorView::new(mtm)),
			ControlKind::Segments => Self::Segments(Segments::create(mtm)),
			ControlKind::Stepper => Self::Stepper(UIStepper::new(mtm)),
			ControlKind::Pages => Self::Pages(UIPageControl::new(mtm)),
			_ => return None,
		};

		if let Some(control) = this.control() {
			listen(
				control,
				owner,
				sel!(ruvoControlChanged:),
				UIControlEvents::ValueChanged,
			);

			if kind == ControlKind::Slider {
				watch_taps(control, owner);
				listen(
					control,
					owner,
					sel!(ruvoControlBegan:),
					UIControlEvents::TouchDown,
				);
				listen(
					control,
					owner,
					sel!(ruvoControlEnded:),
					UIControlEvents::TouchUpInside
						| UIControlEvents::TouchUpOutside
						| UIControlEvents::TouchCancel,
				);
			}
		}

		Some(this)
	}

	/// 操作を受ける部品なら返す。
	fn control(&self) -> Option<&UIControl> {
		match self {
			Self::Switch(view) => Some(view),
			Self::Slider(view) => Some(view),
			Self::Segments(view) => Some(view),
			Self::Stepper(view) => Some(view),
			Self::Pages(view) => Some(view),
			Self::Progress(_) | Self::Spinner(_) => None,
		}
	}
}

impl Part for Basic {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		match self {
			Self::Switch(view) => view,
			Self::Slider(view) => view,
			Self::Progress(view) => view,
			Self::Spinner(view) => view,
			Self::Segments(view) => view,
			Self::Stepper(view) => view,
			Self::Pages(view) => view,
		}
	}

	/// 操作を受ける部品か。
	fn is_interactive(&self) -> bool {
		self.control().is_some()
	}

	/// 値を合わせる。
	fn update(&self, control: &Control, change: Change<'_>) {
		let Change { last, .. } = change;
		let animated = last.is_some();
		let value = control.value.unwrap_or_default();
		let index = control.value.map_or(-1, |value| value as isize);

		match self {
			Self::Switch(view) => {
				if view.isOn() != control.is_on() {
					view.setOn_animated(control.is_on(), animated);
				}
			}
			Self::Slider(view) => {
				// 指で動かしている間は、刻みに丸めた値で引き戻さない。
				if !view.isTracking() && (view.value() - value).abs() > f32::EPSILON {
					view.setValue_animated(value, animated);
				}
			}
			Self::Progress(view) => {
				if (view.progress() - value).abs() > f32::EPSILON {
					view.setProgress_animated(value, animated);
				}
			}
			Self::Spinner(view) => {
				if !view.isAnimating() {
					view.startAnimating();
				}
			}
			Self::Segments(view) => {
				if last.is_none_or(|last| last.items != control.items) {
					view.removeAllSegments();

					for (at, label) in control.items.iter().enumerate() {
						view.insertSegmentWithTitle_atIndex_animated(
							Some(&NSString::from_str(label)),
							at,
							false,
						);
					}
				}

				if view.selectedSegmentIndex() != index {
					view.setSelectedSegmentIndex(index);
				}
			}
			Self::Stepper(view) => {
				// 押した向きだけを知らせるため、部品の値はいつも 0 に戻す。
				view.setMinimumValue(if control.at_min { 0.0 } else { -1.0 });
				view.setMaximumValue(if control.at_max { 0.0 } else { 1.0 });
				view.setValue(0.0);
			}
			Self::Pages(view) => {
				view.setNumberOfPages(control.items.len() as isize);

				if view.currentPage() != index {
					view.setCurrentPage(index);
				}
			}
		}
	}

	/// 色を合わせる。None は OS の標準に戻す。
	fn recolor(&self, control: &Control) {
		let tint = ui_color(control.tint);
		let track = ui_color(control.track);
		let thumb = ui_color(control.thumb);

		match self {
			Self::Switch(view) => {
				view.setOnTintColor(tint.as_deref());
				view.setThumbTintColor(thumb.as_deref());
				// 切っているときの色を変える API はないので、同じ形の背景を後ろに見せる。
				view.setBackgroundColor(track.as_deref());
				view.layer()
					.setCornerRadius(view.intrinsicContentSize().height / 2.0);
			}
			Self::Slider(view) => {
				view.setMinimumTrackTintColor(tint.as_deref());
				view.setMaximumTrackTintColor(track.as_deref());
				view.setThumbTintColor(thumb.as_deref());
			}
			Self::Progress(view) => {
				view.setProgressTintColor(tint.as_deref());
				view.setTrackTintColor(track.as_deref());
			}
			// SAFETY: 色か、標準に戻す nil を受け取る公開されたプロパティ。
			Self::Spinner(view) => unsafe { view.setColor(tint.as_deref()) },
			Self::Segments(view) => view.setSelectedSegmentTintColor(tint.as_deref()),
			Self::Pages(view) => {
				// 標準の点は白いので、明るい背景でも見える色にする。
				let current = tint.unwrap_or_else(UIColor::labelColor);
				let others = track.unwrap_or_else(UIColor::tertiaryLabelColor);

				view.setCurrentPageIndicatorTintColor(Some(&current));
				view.setPageIndicatorTintColor(Some(&others));
			}
			Self::Stepper(_) => {}
		}
	}

	/// 大きさの決まった部品は、枠に合わせて伸ばさない。
	fn size(&self, frame: CGSize, last: Option<&Control>) -> CGSize {
		let natural = self.view().intrinsicContentSize();

		match self {
			Self::Switch(view) => switch_size(view),
			Self::Stepper(_) => natural,
			Self::Progress(_) => CGSize::new(frame.width, natural.height),
			Self::Spinner(view) => {
				let side = frame.width.min(frame.height);
				let style = if side >= LARGE_SPINNER {
					UIActivityIndicatorViewStyle::Large
				} else {
					UIActivityIndicatorViewStyle::Medium
				};

				if view.activityIndicatorViewStyle() != style {
					view.setActivityIndicatorViewStyle(style);
					// 大きさを変えると標準の色に戻る。
					if let Some(last) = last {
						self.recolor(last);
					}
				}

				let natural = view.intrinsicContentSize();
				let scale = side / natural.width.max(1.0);

				view.setTransform(CGAffineTransform {
					a: scale,
					b: 0.0,
					c: 0.0,
					d: scale,
					tx: 0.0,
					ty: 0.0,
				});
				natural
			}
			Self::Slider(_) | Self::Segments(_) | Self::Pages(_) => frame,
		}
	}

	/// 利用者が動かした後の値を返す。
	fn event(&self) -> Option<ControlEvent> {
		Some(ControlEvent::Change(match self {
			Self::Switch(view) => f32::from(u8::from(view.isOn())),
			Self::Slider(view) => view.value(),
			Self::Segments(view) => view.selectedSegmentIndex() as f32,
			Self::Pages(view) => view.currentPage() as f32,
			Self::Stepper(view) => {
				let by = view.value();

				view.setValue(0.0);
				by as f32
			}
			Self::Progress(_) | Self::Spinner(_) => return None,
		}))
	}
}
