//! 選択範囲の端を動かすつまみ。
//!
//! 触れた操作はここで受け止め、Engine のポインターには送らない。

use std::cell::Cell;

use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObjectProtocol, NSSet};
use objc2_ui_kit::{UIColor, UIEvent, UITouch, UIView};
use ruvo_engine::SelectionEnd;
use ruvo_platform::Rect;

use super::controller::RootController;

/// 指で押せる幅。
const WIDTH: f64 = 44.0;

/// 文字の外側で押せる長さ。
const REACH: f64 = 28.0;

/// 丸の直径。
const KNOB: f64 = 12.0;

/// 棒の太さ。
const STEM: f64 = 2.0;

/// [`Handle`] が持つ状態。
pub struct Ivars {
	controller: Weak<RootController>,
	end: SelectionEnd,
	/// 今の端のキャレットの中央。
	caret: Cell<CGPoint>,
	/// 触れた点からキャレットの中央までの距離。指で隠れた端を、そのまま動かすために使う。
	offset: Cell<CGPoint>,
	knob: Retained<UIView>,
	stem: Retained<UIView>,
}

ruvo_host_apple::guarded_class!(
	/// 選択範囲の片方の端に置くビュー。
	// SAFETY: 上書きするメソッドは UIResponder の約束を守る。Drop はない。
	#[unsafe(super(UIView))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	pub struct Handle;

	unsafe impl NSObjectProtocol for Handle {}

	// 親へ渡すと本文のタッチとしても扱われるため、どのメソッドも super を呼ばない。
	impl Handle {
		/// 指が触れた。
		#[unsafe(method(touchesBegan:withEvent:))]
		fn touches_began(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
			let Some((controller, point)) = self.touched(touches) else {
				return;
			};
			let caret = self.ivars().caret.get();

			self.ivars()
				.offset
				.set(CGPoint::new(caret.x - point.x, caret.y - point.y));
			controller.hold_handle(self.ivars().end);
		}

		/// 指が動いた。
		#[unsafe(method(touchesMoved:withEvent:))]
		fn touches_moved(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
			let Some((controller, point)) = self.touched(touches) else {
				return;
			};
			let offset = self.ivars().offset.get();

			controller.drag_handle(CGPoint::new(point.x + offset.x, point.y + offset.y));
		}

		/// 指が離れた。
		#[unsafe(method(touchesEnded:withEvent:))]
		fn touches_ended(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
			self.release_touch();
		}

		/// システムのジェスチャーなどに取られた。選択はその位置に残す。
		#[unsafe(method(touchesCancelled:withEvent:))]
		fn touches_cancelled(&self, _touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
			self.release_touch();
		}
	}
);

impl Handle {
	/// 作成し、描画面の上に隠した状態で置く。
	pub fn new(controller: &RootController, end: SelectionEnd) -> Retained<Self> {
		let mtm = controller.mtm();
		let (knob, stem) = (UIView::new(mtm), UIView::new(mtm));
		let color = UIColor::systemBlueColor();
		let this = Self::alloc(mtm).set_ivars(Ivars {
			controller: Weak::from_retained(&controller.retain()),
			end,
			caret: Cell::new(CGPoint::ZERO),
			offset: Cell::new(CGPoint::ZERO),
			knob: knob.clone(),
			stem: stem.clone(),
		});
		// SAFETY: UIView の initWithFrame: の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };

		for part in [&stem, &knob] {
			part.setBackgroundColor(Some(&color));
			part.setUserInteractionEnabled(false);
			this.addSubview(part);
		}

		knob.layer().setCornerRadius(KNOB / 2.0);
		this.setHidden(true);
		controller.text_view().addSubview(&this);
		this
	}

	/// キャレットの矩形に合わせて置く。先頭は丸を上に、末尾は丸を下に付ける。
	///
	/// 押せる範囲は文字の半分までにし、短い選択でも両方のつまみを押し分けられるようにする。
	pub fn place(&self, caret: Rect) {
		let height = f64::from(caret.height);
		let half = height / 2.0;
		let center = CGPoint::new(
			f64::from(caret.x + caret.width / 2.0),
			f64::from(caret.y) + half,
		);
		let (top, stem_top, knob_top) = match self.ivars().end {
			SelectionEnd::Start => (center.y - half - REACH, REACH, REACH - KNOB + STEM),
			SelectionEnd::End => (center.y, -half, half - STEM),
		};

		self.ivars().caret.set(center);
		self.setFrame(rect(center.x - WIDTH / 2.0, top, WIDTH, half + REACH));
		self.ivars()
			.stem
			.setFrame(rect((WIDTH - STEM) / 2.0, stem_top, STEM, height));
		self.ivars()
			.knob
			.setFrame(rect((WIDTH - KNOB) / 2.0, knob_top, KNOB, KNOB));
		self.setHidden(false);
	}

	/// 操作の相手と、描画面での指の位置を返す。
	fn touched(&self, touches: &NSSet<UITouch>) -> Option<(Retained<RootController>, CGPoint)> {
		let controller = self.ivars().controller.load()?;
		let point = touches
			.anyObject()?
			.locationInView(Some(controller.text_view()));

		Some((controller, point))
	}

	/// つまみを離したことを伝える。
	fn release_touch(&self) {
		if let Some(controller) = self.ivars().controller.load() {
			controller.release_handle();
		}
	}
}

/// 左上の位置と大きさから矩形を作る。
fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
	CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}
