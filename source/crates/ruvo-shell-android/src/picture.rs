//! 写真に記録された撮影方向を、画素の並びに反映する。
//!
//! 主な機能
//! - EXIF の向き（1〜8）に応じた回転と反転
//!
//! Android の BitmapFactory は JPEG の向きを無視するので、読んだ後にここで直す。

use crate::services::Image;

/// 1画素のバイト数。
const PIXEL: usize = 4;

/// 画像を正しい向きに直す。向きが分からないか、画素の数が合わなければ、そのまま返す。
pub fn upright(image: Image, orientation: i32) -> Image {
	let (width, height) = (usize::from(image.width), usize::from(image.height));

	if !(2..=8).contains(&orientation) || image.pixels.len() != width * height * PIXEL {
		return image;
	}

	// 5 以上は縦と横が入れ替わる。
	let turned = orientation >= 5;
	let (columns, rows) = if turned {
		(height, width)
	} else {
		(width, height)
	};
	let mut pixels = Vec::with_capacity(image.pixels.len());

	for y in 0..rows {
		for x in 0..columns {
			let (from_x, from_y) = match orientation {
				2 => (width - 1 - x, y),
				3 => (width - 1 - x, height - 1 - y),
				4 => (x, height - 1 - y),
				5 => (y, x),
				6 => (y, height - 1 - x),
				7 => (width - 1 - y, height - 1 - x),
				_ => (width - 1 - y, x),
			};
			let start = (from_y * width + from_x) * PIXEL;

			pixels.extend_from_slice(&image.pixels[start..start + PIXEL]);
		}
	}

	let natural = image.natural;
	let (width, height, natural) = if turned {
		let natural = ruvo_platform::Size {
			width: natural.height,
			height: natural.width,
		};

		(image.height, image.width, natural)
	} else {
		(image.width, image.height, natural)
	};

	Image {
		width,
		height,
		pixels,
		natural,
	}
}
