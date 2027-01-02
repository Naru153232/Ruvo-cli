//! UITextInput が使う、文字の位置と範囲の型。
//!
//! 主な機能
//! - UIKit に渡す位置と範囲
//! - 選択範囲を覆う矩形
//!
//! 位置は NSString と同じく、先頭からの UTF-16 の数で表す。

use std::ops::Range;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_core_foundation::{CGAffineTransform, CGRect};
use objc2_foundation::NSObjectProtocol;
use objc2_ui_kit::{NSWritingDirection, UITextPosition, UITextRange, UITextSelectionRect};

ruvo_host_apple::guarded_class!(
	/// 文字と文字の間の位置。
	// SAFETY: UITextPosition は継承して使う型で、上書きが必要なものはない。Drop はない。
	#[unsafe(super(UITextPosition))]
	#[thread_kind = MainThreadOnly]
	#[ivars = usize]
	pub struct TextPosition;

	unsafe impl NSObjectProtocol for TextPosition {}
);

impl TextPosition {
	/// 位置を作る。
	pub fn create(index: usize, mtm: MainThreadMarker) -> Retained<UITextPosition> {
		let this = Self::alloc(mtm).set_ivars(index);
		// SAFETY: UITextPosition の init の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), init] };

		this.into_super()
	}

	/// UIKit から渡された位置を番号に戻す。渡されるのは、このホストが作ったものだけ。
	pub fn index(position: &UITextPosition) -> usize {
		position
			.downcast_ref::<Self>()
			.map_or(0, |position| *position.ivars())
	}
}

ruvo_host_apple::guarded_class!(
	/// 文字の範囲。
	// SAFETY: UITextRange が求める isEmpty、start、end を上書きしている。Drop はない。
	#[unsafe(super(UITextRange))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Range<usize>]
	pub struct TextRange;

	impl TextRange {
		/// 空の範囲かを返す。
		#[unsafe(method(isEmpty))]
		fn is_empty(&self) -> bool {
			self.ivars().is_empty()
		}

		/// 始まりの位置を返す。
		#[unsafe(method_id(start))]
		fn start(&self) -> Retained<UITextPosition> {
			on_panic!(TextPosition::create(0, self.mtm()));
			TextPosition::create(self.ivars().start, self.mtm())
		}

		/// 終わりの位置を返す。
		#[unsafe(method_id(end))]
		fn end(&self) -> Retained<UITextPosition> {
			on_panic!(TextPosition::create(0, self.mtm()));
			TextPosition::create(self.ivars().end, self.mtm())
		}
	}

	unsafe impl NSObjectProtocol for TextRange {}
);

impl TextRange {
	/// 範囲を作る。
	pub fn create(range: Range<usize>, mtm: MainThreadMarker) -> Retained<UITextRange> {
		let this = Self::alloc(mtm).set_ivars(range);
		// SAFETY: UITextRange の init の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), init] };

		this.into_super()
	}

	/// UIKit から渡された範囲を番号に戻す。
	pub fn range(range: &UITextRange) -> Range<usize> {
		range
			.downcast_ref::<Self>()
			.map_or(0..0, |range| range.ivars().clone())
	}
}

/// 選択範囲のうち1行分の矩形。
pub struct SelectionRectIvars {
	rect: CGRect,
	first: bool,
	last: bool,
}

ruvo_host_apple::guarded_class!(
	/// UIKit に渡す選択範囲の矩形。
	// SAFETY: UITextSelectionRect が求めるメソッドをすべて上書きしている。Drop はない。
	#[unsafe(super(UITextSelectionRect))]
	#[thread_kind = MainThreadOnly]
	#[ivars = SelectionRectIvars]
	pub struct SelectionRect;

	impl SelectionRect {
		/// 矩形を返す。
		#[unsafe(method(rect))]
		fn rect(&self) -> CGRect {
			self.ivars().rect
		}

		/// 書字方向を返す。向きの判定は OS に任せる。
		#[unsafe(method(writingDirection))]
		fn writing_direction(&self) -> NSWritingDirection {
			on_panic!(NSWritingDirection::Natural);
			NSWritingDirection::Natural
		}

		/// 選択の始まりを含むかを返す。
		#[unsafe(method(containsStart))]
		fn contains_start(&self) -> bool {
			self.ivars().first
		}

		/// 選択の終わりを含むかを返す。
		#[unsafe(method(containsEnd))]
		fn contains_end(&self) -> bool {
			self.ivars().last
		}

		/// 縦書きかを返す。縦書きには対応していない。
		#[unsafe(method(isVertical))]
		fn is_vertical(&self) -> bool {
			false
		}

		/// 変形を返す。矩形は変形後の位置なので、何も変えない。
		#[unsafe(method(transform))]
		fn transform(&self) -> CGAffineTransform {
			CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 }
		}
	}

	unsafe impl NSObjectProtocol for SelectionRect {}
);

impl SelectionRect {
	/// 1行分の矩形を作る。`first` と `last` は選択の両端を含むか。
	pub fn create(
		rect: CGRect,
		first: bool,
		last: bool,
		mtm: MainThreadMarker,
	) -> Retained<UITextSelectionRect> {
		let this = Self::alloc(mtm).set_ivars(SelectionRectIvars { rect, first, last });
		// SAFETY: UITextSelectionRect の init の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), init] };

		this.into_super()
	}
}
