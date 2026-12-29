//! 帯を押したら、その位置へ動くスライダー。
//!
//! UISlider は、つまみに触れたときだけ動く。ほかの OS と Ruvo の描画に合わせて、帯を押したときも動かす。
//! 触れただけで動かすと、上から始めたスクロールで値が変わるので、押して離したときに動かす。

use objc2::{MainThreadOnly, sel};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_ui_kit::{UIControl, UISlider, UITapGestureRecognizer as Tap};

use super::super::controller::RootController;
use super::Moment;

/// 押した位置の割合を返す。つまみの中心が動く範囲で測る。`first` と `last` は、値が端のときの
/// つまみの枠。
fn fraction(at: CGPoint, first: CGRect, last: CGRect) -> f32 {
	let middle = |rect: CGRect| rect.origin.x + rect.size.width / 2.0;
	let (start, end) = (middle(first), middle(last));

	if (end - start).abs() < 1.0 {
		return 0.0;
	}

	((at.x - start) / (end - start)).clamp(0.0, 1.0) as f32
}

/// 帯を押したことを `owner` に知らせるようにする。
pub fn watch_taps(slider: &UIControl, owner: &RootController) {
	// SAFETY: 同じメインスレッドで生存中のコントローラーを非所有のターゲットにする。
	// 認識器は部品のビューが保持し、引数一個のメソッドを同じクラスに定義している。
	let tap = unsafe {
		Tap::initWithTarget_action(
			Tap::alloc(owner.mtm()),
			Some(owner),
			Some(sel!(ruvoSliderTap:)),
		)
	};

	slider.addGestureRecognizer(&tap);
}

impl RootController {
	/// 押した位置へ動かし、つまみを引いたときと同じ順に知らせる。
	pub(in super::super) fn move_slider(&self, tap: &Tap) {
		let Some(view) = tap.view() else {
			return;
		};
		let Some(slider) = view.downcast_ref::<UISlider>() else {
			return;
		};
		let at = tap.locationInView(Some(slider));
		let bounds = slider.bounds();
		let track = slider.trackRectForBounds(bounds);
		let thumb = |value| slider.thumbRectForBounds_trackRect_value(bounds, track, value);
		let now = thumb(slider.value());

		// つまみを押しただけでは動かさない。
		if (now.origin.x..=now.origin.x + now.size.width).contains(&at.x) {
			return;
		}

		let (low, high) = (slider.minimumValue(), slider.maximumValue());
		let part = fraction(at, thumb(low), thumb(high));

		self.control_moved(slider, Moment::Began);
		slider.setValue_animated(low + (high - low) * part, true);
		self.control_moved(slider, Moment::Changed);
		self.control_moved(slider, Moment::Ended);
	}
}
