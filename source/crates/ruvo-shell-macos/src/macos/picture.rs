//! 画像ファイルを、描画に使う画素へ展開する。
//!
//! 主な機能
//! - OS が読める形式の展開と、sRGB の乗算済み RGBA8 への変換
//! - 写真に記録された向きの反映

use std::ffi::c_void;

use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
	CFData, CFNumber, CFString, CFType, CGAffineTransform, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
	CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
	CGInterpolationQuality, kCGColorSpaceSRGB,
};
use objc2_image_io::{CGImageSource, kCGImagePropertyOrientation};
use ruvo_platform::Size;
use ruvo_render_cpu::DecodedImage as Picture;
use ruvo_shell_macos::picture::{MAX_SIDE, fit_within, is_sideways, upright};

/// ファイルの中身を展開する。読めない形式なら `None`。
pub fn decode(data: &[u8]) -> Option<Picture> {
	decode_within(data, MAX_SIDE)
}

/// 描画の途中で展開し直す。途中で作る大きなオブジェクトを、次の画像の前に解放する。
pub fn decode_again(data: &[u8], max: u16) -> Option<Picture> {
	autoreleasepool(|_| decode_within(data, max))
}

/// 長い辺が `max` に収まるように縮めて展開する。読めない形式なら `None`。
pub fn decode_within(data: &[u8], max: u16) -> Option<Picture> {
	// SAFETY: 追加の指定は渡さない。元のデータは CFData に複製する。
	let source = unsafe { CGImageSource::with_data(&CFData::from_bytes(data), None) }?;
	// SAFETY: 生存中の source から番号を読むだけである。
	let index = unsafe { source.primary_image_index() };
	// SAFETY: 番号は source が返したもので、追加の指定は渡さない。
	let image = unsafe { source.image_at_index(index, None) }?;
	let orientation = orientation(&source, index);
	let stored = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
	let drawn = fit_within(stored.0, stored.1, max)?;
	let (size, (width, height)) = if is_sideways(orientation) {
		((stored.1, stored.0), (drawn.1, drawn.0))
	} else {
		(stored, drawn)
	};
	let row = usize::from(width) * 4;
	let mut pixels = vec![0u8; row * usize::from(height)];
	// SAFETY: 定数の参照は CoreGraphics が用意し、変更されない。
	let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
	// SAFETY: pixels は row × height バイトあり、描画先の context より長く生きる。描き終えて
	// context を破棄するまで、ほかからは読み書きしない。
	let context = unsafe {
		CGBitmapContextCreate(
			pixels.as_mut_ptr().cast::<c_void>(),
			width.into(),
			height.into(),
			8,
			row,
			Some(&space),
			CGImageAlphaInfo::PremultipliedLast.0,
		)
	}?;
	let target = CGRect::new(CGPoint::ZERO, CGSize::new(drawn.0.into(), drawn.1.into()));
	let [a, b, c, d, tx, ty] = upright(orientation, drawn.0.into(), drawn.1.into());

	CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::High);
	CGContext::concat_ctm(Some(&context), CGAffineTransform { a, b, c, d, tx, ty });
	CGContext::draw_image(Some(&context), target, Some(&image));
	drop(context);
	Some(Picture {
		width,
		height,
		pixels,
		natural: Size {
			width: size.0 as f32,
			height: size.1 as f32,
		},
	})
}

/// 記録された向きを Exif の値で返す。記録がなければ、向きを変えない1になる。
fn orientation(source: &CGImageSource, index: usize) -> i32 {
	// SAFETY: 番号は source が返したもので、追加の指定は渡さない。
	let properties = unsafe { source.properties_at_index(index, None) };
	let value = properties.and_then(|properties| {
		// SAFETY: ImageIO の属性の辞書は、キーが文字列で、値が Core Foundation の型である。
		let properties = unsafe { properties.cast_unchecked::<CFString, CFType>() };

		// SAFETY: キーは ImageIO が用意する定数で、変更されない。
		properties.get(unsafe { kCGImagePropertyOrientation })
	});

	value
		.and_then(|value| value.downcast_ref::<CFNumber>()?.as_i32())
		.unwrap_or(1)
}
