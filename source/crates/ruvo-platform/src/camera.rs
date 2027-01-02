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

/// Engine の処理後に OS へ渡す、撮影の開始と中止。
#[derive(Default)]
pub struct PendingCapture {
	start: Option<u64>,
	stop: Option<u64>,
}

impl PendingCapture {
	/// 次に開始する撮影を記録する。Engine は同時に一度だけ撮影を頼む。
	pub fn start(&mut self, token: u64) {
		self.start = Some(token);
	}

	/// 開始前なら依頼を捨てる。開始後であれば OS 側にも中止を伝える。
	pub fn cancel(&mut self, token: u64) {
		if self.start.take_if(|pending| *pending == token).is_none() {
			self.stop = Some(token);
		}
	}

	/// 前の撮影を止めてから次を開始する。OS からの再入に備え、依頼はここで消費する。
	pub fn apply(self, cancel: impl FnOnce(u64), start: impl FnOnce(u64)) {
		if let Some(token) = self.stop {
			cancel(token);
		}
		if let Some(token) = self.start {
			start(token);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 許可待ちの中止と次の撮影を同時に受けて、その撮影も開始前に取りやめる。
	#[test]
	fn cancels_before_starting_the_next_capture() {
		let mut queue = PendingCapture::default();
		let events = std::cell::RefCell::new(Vec::new());

		queue.cancel(1);
		queue.start(2);
		queue.cancel(2);
		queue.apply(|n| events.borrow_mut().push(n), |_| panic!("取り消し済み"));
		assert_eq!(events.take(), [1]);

		let mut queue = PendingCapture::default();
		queue.start(4);
		queue.cancel(3);
		queue.apply(
			|n| events.borrow_mut().push(n),
			|n| events.borrow_mut().push(n),
		);
		assert_eq!(events.take(), [3, 4]);
	}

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
