//! 音声と動画の再生のうち、OS に依存しない部分。
//!
//! 主な機能
//! - Engine の指示を受ける再生のまとまりの形
//! - 動画を要素の枠に合わせる計算
//!
//! 再生そのものは、Windows は Media Foundation、Linux は GStreamer を使い、各ホストが持つ。

use ruvo_platform::{DeviceError, MediaCommand, MediaKind, MediaSource, MediaSupport};
#[cfg(feature = "video")]
use ruvo_platform::{Rect, VideoFit};

/// 番号ごとの再生。Engine の処理中に呼ぶので、変化はその場で返さず、後からホストが取り出す。
pub trait Players {
	/// この環境で再生できるものを返す。
	fn support(&self) -> MediaSupport;

	/// 開いて準備を始める。止まった状態で始まる。
	fn open(&self, id: u64, kind: MediaKind, source: MediaSource) -> Result<(), DeviceError>;

	/// 開いた再生に指示する。知らない番号は無視する。
	fn control(&self, id: u64, command: MediaCommand);
}

/// 大きさ `size` の動画を `frame` に合わせて置く四角形を返す。`Cover` では枠からはみ出す。
///
/// 大きさがまだ分からないか、枠がなければ `None`。
#[cfg(feature = "video")]
pub fn fit_video(frame: Rect, size: (u32, u32), fit: VideoFit) -> Option<Rect> {
	let (width, height) = (size.0 as f32, size.1 as f32);

	if width <= 0.0 || height <= 0.0 || frame.width <= 0.0 || frame.height <= 0.0 {
		return None;
	}

	let across = frame.width / width;
	let down = frame.height / height;
	let scale = match fit {
		VideoFit::Contain => across.min(down),
		VideoFit::Cover => across.max(down),
		VideoFit::Fill => return Some(frame),
	};
	let (width, height) = (width * scale, height * scale);

	Some(Rect::new(
		frame.x + (frame.width - width) / 2.0,
		frame.y + (frame.height - height) / 2.0,
		width,
		height,
	))
}

#[cfg(all(test, feature = "video"))]
mod tests {
	use super::*;

	/// 横長の動画を正方形の枠に置き、合わせ方ごとの位置を確かめる。
	#[test]
	fn fits_wide_video_in_square() {
		let frame = Rect::new(10.0, 20.0, 100.0, 100.0);
		let fit = |fit| fit_video(frame, (200, 100), fit);

		assert_eq!(
			fit(VideoFit::Contain),
			Some(Rect::new(10.0, 45.0, 100.0, 50.0))
		);
		assert_eq!(
			fit(VideoFit::Cover),
			Some(Rect::new(-40.0, 20.0, 200.0, 100.0))
		);
		assert_eq!(fit(VideoFit::Fill), Some(frame));
	}

	/// 大きさの分からない動画と、つぶれた枠では置かない。
	#[test]
	fn skips_unknown_size_and_empty_frame() {
		let frame = Rect::new(0.0, 0.0, 100.0, 100.0);
		let empty = Rect::new(0.0, 0.0, 100.0, 0.0);

		assert_eq!(fit_video(frame, (0, 0), VideoFit::Fill), None);
		assert_eq!(fit_video(empty, (200, 100), VideoFit::Contain), None);
	}
}
