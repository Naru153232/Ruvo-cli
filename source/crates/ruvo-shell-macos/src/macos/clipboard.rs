//! クリップボードの文字列と画像を、利用者の操作に応じて一度だけ扱う。内容は記録しない。

use objc2::runtime::AnyObject;
use objc2_app_kit::{
	NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardTypePNG,
	NSPasteboardTypeString, NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSData, NSDictionary, NSString};
use ruvo_platform::{DeviceError, FILE_BYTES, ServiceReply};

/// 文字列がなければ None。
pub fn read_text() -> Result<ServiceReply, DeviceError> {
	// SAFETY: AppKit が用意する定数で、変更されない。
	let kind = unsafe { NSPasteboardTypeString };
	let text = NSPasteboard::generalPasteboard()
		.stringForType(kind)
		.map(|text| text.to_string());

	if text.as_ref().is_some_and(|text| text.len() > FILE_BYTES) {
		return Err(DeviceError::TooLarge);
	}

	Ok(ServiceReply::ClipboardText(text))
}

/// PNG がなければ、多くのアプリが置く TIFF を PNG に直す。
pub fn read_image() -> Result<ServiceReply, DeviceError> {
	let board = NSPasteboard::generalPasteboard();
	// SAFETY: AppKit が用意する定数で、変更されない。
	let (png, tiff) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
	let data = match board.dataForType(png) {
		Some(data) => Some(data),
		None => match board.dataForType(tiff) {
			Some(data) => Some(to_png(&data)?),
			None => None,
		},
	};

	if data.as_ref().is_some_and(|data| data.len() > FILE_BYTES) {
		return Err(DeviceError::TooLarge);
	}

	Ok(ServiceReply::ClipboardImage(data.map(|data| data.to_vec())))
}

/// 画像を読み直して PNG にする。
fn to_png(source: &NSData) -> Result<objc2::rc::Retained<NSData>, DeviceError> {
	let image = NSBitmapImageRep::imageRepWithData(source).ok_or(DeviceError::Corrupt)?;
	let options = NSDictionary::<NSString, AnyObject>::new();

	// SAFETY: 追加の指定を持たない辞書を渡す。
	unsafe { image.representationUsingType_properties(NSBitmapImageFileType::PNG, &options) }
		.ok_or(DeviceError::Corrupt)
}

/// 内容を差し替える。
pub fn write_image(data: &[u8]) -> Result<ServiceReply, DeviceError> {
	let board = NSPasteboard::generalPasteboard();
	// SAFETY: AppKit が用意する定数で、変更されない。
	let kind = unsafe { NSPasteboardTypePNG };

	board.clearContents();

	if !board.setData_forType(Some(&NSData::with_bytes(data)), kind) {
		return Err(DeviceError::Io);
	}

	Ok(ServiceReply::Done)
}
