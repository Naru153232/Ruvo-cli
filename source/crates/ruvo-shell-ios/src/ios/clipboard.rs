//! クリップボードの文字列と画像を、利用者の操作に応じて一度だけ扱う。内容は記録しない。

use objc2::AllocAnyThread;
use objc2_foundation::NSData;
use objc2_ui_kit::{UIImage, UIPasteboard};
use ruvo_platform::{DeviceError, FILE_BYTES, ServiceReply};

/// 文字列がなければ None。OS が利用者に貼り付けの許可を求めることがある。
pub fn read_text() -> Result<ServiceReply, DeviceError> {
	// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
	let text = unsafe { UIPasteboard::generalPasteboard().string() }.map(|text| text.to_string());

	if text.as_ref().is_some_and(|text| text.len() > FILE_BYTES) {
		return Err(DeviceError::TooLarge);
	}

	Ok(ServiceReply::ClipboardText(text))
}

/// 画像を PNG にして返す。
pub fn read_image() -> Result<ServiceReply, DeviceError> {
	// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
	let image = unsafe { UIPasteboard::generalPasteboard().image() };
	let Some(image) = image else {
		return Ok(ServiceReply::ClipboardImage(None));
	};
	let data = image.png_representation().ok_or(DeviceError::Corrupt)?;

	if data.len() > FILE_BYTES {
		return Err(DeviceError::TooLarge);
	}

	Ok(ServiceReply::ClipboardImage(Some(data.to_vec())))
}

/// 読める画像だけを書く。
pub fn write_image(data: &[u8]) -> Result<ServiceReply, DeviceError> {
	let image = UIImage::initWithData(UIImage::alloc(), &NSData::with_bytes(data))
		.ok_or(DeviceError::Corrupt)?;

	// SAFETY: メインスレッドで、保持している画像を渡す。
	unsafe { UIPasteboard::generalPasteboard().setImage(Some(&image)) };
	Ok(ServiceReply::Done)
}
