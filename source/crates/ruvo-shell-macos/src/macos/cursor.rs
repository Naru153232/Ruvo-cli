//! マウスカーソルの形を AppKit の値に直す。
//!
//! 主な機能
//! - CSS の `cursor` に対応する NSCursor の選択

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSCursor, NSImage};
use objc2_foundation::{NSPoint, NSSize};
use ruvo_platform::Cursor;

/// カーソルを返す。macOS にない形は矢印にする。
pub fn native(cursor: Cursor) -> Retained<NSCursor> {
	match cursor {
		Cursor::Pointer => NSCursor::pointingHandCursor(),
		Cursor::Text => NSCursor::IBeamCursor(),
		Cursor::Grab => NSCursor::openHandCursor(),
		Cursor::Grabbing => NSCursor::closedHandCursor(),
		Cursor::NotAllowed => NSCursor::operationNotAllowedCursor(),
		Cursor::Crosshair => NSCursor::crosshairCursor(),
		// 置き換え先は macOS 15 からしか使えない。
		#[allow(deprecated)]
		Cursor::ColResize => NSCursor::resizeLeftRightCursor(),
		#[allow(deprecated)]
		Cursor::RowResize => NSCursor::resizeUpDownCursor(),
		Cursor::None => {
			// 何も描かれていない画像を使う。NSCursor::hide は、ほかの場所にも影響する。
			let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(16.0, 16.0));

			NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &image, NSPoint::ZERO)
		}
		Cursor::Default | Cursor::Move | Cursor::Wait => NSCursor::arrowCursor(),
	}
}
