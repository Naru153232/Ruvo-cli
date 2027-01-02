//! 展開した画像と、その大きさの決定。
//!
//! 主な機能
//! - 大きすぎる画像を、縦横比を保って縮める

use ruvo_platform::Size;

/// 展開した画像の、幅と高さの上限。1枚で使うメモリを約64MBまでに抑える。
pub const MAX_SIDE: u16 = 4096;

/// 展開する前の画素の数の上限。小さなファイルに巨大な大きさを書いた画像で、メモリを使い切らせない。
const MAX_PIXELS: u64 = 100_000_000;

/// 展開した画像。
pub struct Picture {
	pub width: u16,
	pub height: u16,
	/// RGBA8（アルファ乗算済み）の画素。
	pub pixels: Vec<u8>,
	/// 縮める前の大きさ。配置にはこちらを使う。
	pub size: Size,
}

impl From<Picture> for ruvo_render_cpu::DecodedImage {
	/// 配置には元の大きさを使い、展開済みの画素は複製せずに渡す。
	fn from(picture: Picture) -> Self {
		Self {
			width: picture.width,
			height: picture.height,
			pixels: picture.pixels,
			natural: picture.size,
		}
	}
}

/// 上限に収まる大きさを返す。どちらかが0か、画素が多すぎれば `None`。展開する前に呼ぶ。
pub fn fit(width: u32, height: u32) -> Option<(u16, u16)> {
	fit_within(width, height, MAX_SIDE)
}

/// 長い辺が `max` に収まる大きさを返す。断る条件は [`fit`] と同じ。
pub fn fit_within(width: u32, height: u32, max: u16) -> Option<(u16, u16)> {
	let pixels = u64::from(width) * u64::from(height);

	if pixels == 0 || pixels > MAX_PIXELS {
		return None;
	}

	let ratio = (f64::from(max) / f64::from(width.max(height))).min(1.0);
	let side = |length: u32| (f64::from(length) * ratio).round().max(1.0) as u16;

	Some((side(width), side(height)))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 大きな画像は縮め、展開するとメモリを使い切る大きさは断る。
	#[test]
	fn limits_pictures_before_decoding() {
		assert_eq!(fit(8192, 4096), Some((4096, 2048)));
		assert_eq!(fit_within(8192, 4096, 1024), Some((1024, 512)));
		assert_eq!(fit_within(100, 50, 1024), Some((100, 50)));
		assert_eq!(fit(1_000_000, 1), Some((4096, 1)));
		assert_eq!(fit(0, 10), None);
		assert_eq!(fit(60_000, 60_000), None);
		assert_eq!(fit(u32::MAX, u32::MAX), None);
	}
}
