//! カメラから受け取れるものを、寸法を検査した小さな RGBA 画像一枚に絞る。

use crate::DeviceError;

/// 上から順に並んだ乗算済み RGBA8 の画素。ファイル名、位置情報、元画像は受け取らない。
pub struct CameraFrame {
	width: u16,
	height: u16,
	pixels: Vec<u8>,
}

impl CameraFrame {
	/// 同時に一枚、長辺 640 ピクセルまで。画素の領域は最大 1,638,400 バイト。
	pub const MAX_SIDE: usize = 640;

	/// ホストの数値やバイト列を信用せず、乗算の前に寸法を制限する。
	pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Result<Self, DeviceError> {
		if width > Self::MAX_SIDE || height > Self::MAX_SIDE {
			return Err(DeviceError::TooLarge);
		}

		if width == 0 || height == 0 || pixels.len() != width * height * 4 {
			return Err(DeviceError::Corrupt);
		}

		Ok(Self {
			width: width as u16,
			height: height as u16,
			pixels,
		})
	}

	/// 画素単位の幅を返す。
	pub fn width(&self) -> u16 {
		self.width
	}

	/// 画素単位の高さを返す。
	pub fn height(&self) -> u16 {
		self.height
	}

	/// 画像を描画先へ渡す間だけメモリを貸す。
	pub fn pixels(&self) -> &[u8] {
		&self.pixels
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 寸法の乗算があふれる入力、長さの過不足と正しい上限を確認する。
	#[test]
	fn validates_pixels() {
		for (w, h, len) in [(0, 2, 0), (1, 0, 0), (2, 3, 23), (2, 3, 25)] {
			assert_eq!(
				CameraFrame::new(w, h, vec![0; len]).err(),
				Some(DeviceError::Corrupt)
			);
		}

		for (w, h) in [(usize::MAX, usize::MAX), (1, 641), (641, 1)] {
			assert_eq!(
				CameraFrame::new(w, h, vec![]).err(),
				Some(DeviceError::TooLarge)
			);
		}

		let frame = CameraFrame::new(640, 1, vec![7; 2560]).unwrap();

		assert_eq!(
			(frame.width(), frame.height(), frame.pixels().len()),
			(640, 1, 2560)
		);
	}
}
