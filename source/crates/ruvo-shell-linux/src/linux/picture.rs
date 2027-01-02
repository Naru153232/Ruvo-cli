//! アプリに含まれる画像を展開する。
//!
//! 主な機能
//! - PNG、JPEG、GIF、WebP の1枚目の読み込みと、写真の向きの反映
//! - 大きすぎる画像の縮小

use ruvo_platform::msg;
use std::io::Cursor;

use image::error::{LimitError, LimitErrorKind};
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageError, ImageReader, ImageResult};
use ruvo_desktop::{MAX_SIDE, Picture, fit, fit_within};
use ruvo_platform::Size;

/// 画像を展開する。読めない形式なら `None`。
pub fn decode(data: &[u8]) -> Option<Picture> {
	decode_within(data, MAX_SIDE)
}

/// 長い辺が `max` 画素に収まるように展開する。読めない形式なら `None`。
pub fn decode_within(data: &[u8], max: u16) -> Option<Picture> {
	let image = match read(data) {
		Ok(image) => image,
		Err(error) => {
			eprintln!("[warn] {}", msg!("image.decode_colon", error));
			return None;
		}
	};
	let size = Size {
		width: image.width() as f32,
		height: image.height() as f32,
	};
	let (width, height) = fit_within(image.width(), image.height(), max)?;
	let image = if (u32::from(width), u32::from(height)) == (image.width(), image.height()) {
		image
	} else {
		image.resize_exact(width.into(), height.into(), FilterType::Triangle)
	};
	let mut pixels = image.into_rgba8().into_raw();

	premultiply(&mut pixels);

	Some(Picture {
		width,
		height,
		pixels,
		size,
	})
}

/// 形式を中身から判定して読み、写真に記録された向きに直す。
fn read(data: &[u8]) -> ImageResult<DynamicImage> {
	let mut decoder = ImageReader::new(Cursor::new(data))
		.with_guessed_format()?
		.into_decoder()?;
	let (width, height) = decoder.dimensions();

	// from_decoder は大きさを確かめずに、画素の分のメモリを確保する。
	if fit(width, height).is_none() {
		return Err(ImageError::Limits(LimitError::from_kind(
			LimitErrorKind::DimensionError,
		)));
	}

	let orientation = decoder.orientation()?;
	let mut image = DynamicImage::from_decoder(decoder)?;

	image.apply_orientation(orientation);
	Ok(image)
}

/// 色にアルファを掛ける。
fn premultiply(pixels: &mut [u8]) {
	for pixel in pixels.as_chunks_mut::<4>().0 {
		let alpha = u16::from(pixel[3]);

		if alpha == 255 {
			continue;
		}

		for channel in &mut pixel[..3] {
			*channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// PNG の一区切りを作る。
	fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
		let body = [kind.as_slice(), data].concat();
		let mut crc = u32::MAX;

		for byte in &body {
			crc ^= u32::from(*byte);

			for _ in 0..8 {
				crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
			}
		}

		[
			(data.len() as u32).to_be_bytes().as_slice(),
			&body,
			&(!crc).to_be_bytes(),
		]
		.concat()
	}

	/// 数十バイトのファイルが巨大な大きさを名乗っても、メモリを確保する前に断る。
	#[test]
	fn refuses_declared_huge_size() {
		let side = 60_000u32.to_be_bytes();
		let header = [side.as_slice(), &side, &[8, 6, 0, 0, 0]].concat();
		let file = [
			b"\x89PNG\r\n\x1a\n".as_slice(),
			&chunk(b"IHDR", &header),
			&chunk(b"IDAT", &[]),
		]
		.concat();

		assert!(matches!(read(&file), Err(ImageError::Limits(_))));
	}
}
