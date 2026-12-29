//! 撮影した写真を、画面に置く小さなプレビューへ収める寸法を求める。

/// 受け付ける元画像の画素数。これより大きい写真は縮小前の展開でメモリを使いすぎる。
const MAX_PIXELS: f64 = 100_000_000.0;

/// 縦横比を保ち、長辺を `limit` 以下にする。拡大はしない。
///
/// 寸法が数値でない、空、または大きすぎる場合は `None`。
pub fn fit(width: f64, height: f64, limit: usize) -> Option<(u16, u16)> {
	if !(width >= 1.0 && height >= 1.0 && width * height <= MAX_PIXELS) {
		return None;
	}

	let ratio = (limit as f64 / width.max(height)).min(1.0);
	let side = |length: f64| (length * ratio).round().clamp(1.0, limit as f64) as u16;

	Some((side(width), side(height)))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 横長と縦長の長辺をそろえ、小さい写真や極端に細い写真も壊さない。
	#[test]
	fn keeps_the_aspect_ratio() {
		assert_eq!(fit(4032.0, 3024.0, 640), Some((640, 480)));
		assert_eq!(fit(3024.0, 4032.0, 640), Some((480, 640)));
		assert_eq!(fit(320.0, 160.0, 640), Some((320, 160)));
		assert_eq!(fit(640.0, 640.0, 640), Some((640, 640)));
		assert_eq!(fit(8000.0, 2.0, 640), Some((640, 1)));
	}

	/// OS から届いた数値でも、空、非有限、過大な寸法では領域を確保しない。
	#[test]
	fn rejects_unusable_sizes() {
		for (width, height) in [
			(0.0, 10.0),
			(10.0, 0.0),
			(-1.0, -1.0),
			(f64::NAN, 10.0),
			(f64::INFINITY, 1.0),
			(20_000.0, 20_000.0),
		] {
			assert_eq!(fit(width, height, 640), None);
		}
	}
}
