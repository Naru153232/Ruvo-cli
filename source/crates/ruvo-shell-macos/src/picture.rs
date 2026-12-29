//! 画像を展開するときの大きさと向きを決める。
//!
//! 主な機能
//! - 大きすぎる画像を、縦横比を保って縮める
//! - 写真に記録された向きを、座標の変換に直す

/// 展開した画像の、幅と高さの上限。1枚で使うメモリを約64MBまでに抑える。
pub const MAX_SIDE: u16 = 4096;

/// 展開する前の画素の数の上限。小さなファイルに巨大な大きさを書いた画像で、メモリを使い切らせない。
const MAX_PIXELS: u64 = 100_000_000;

/// [`MAX_SIDE`] に収まる大きさを返す。どちらかが0なら `None`。
pub fn fit(width: usize, height: usize) -> Option<(u16, u16)> {
	fit_within(width, height, MAX_SIDE)
}

/// 長い辺が `max` に収まる大きさを返す。どちらかが0か、画素が多すぎれば `None`。
pub fn fit_within(width: usize, height: usize, max: u16) -> Option<(u16, u16)> {
	let longest = width.max(height);

	let pixels = (width as u64).saturating_mul(height as u64);

	if pixels == 0 || pixels > MAX_PIXELS {
		return None;
	}

	let ratio = (f64::from(max) / longest as f64).min(1.0);
	let side = |length: usize| (length as f64 * ratio).round().max(1.0) as u16;

	Some((side(width), side(height)))
}

/// 記録された向きが、縦横を入れ替えるものかを返す。
pub fn is_sideways(orientation: i32) -> bool {
	(5..=8).contains(&orientation)
}

/// 記録された向きを正す変換を、`x' = a x + c y + tx`、`y' = b x + d y + ty` の
/// `[a, b, c, d, tx, ty]` で返す。
///
/// 座標は Core Graphics と同じく左下を原点とする。`width` と `height` は向きを正す前の大きさ。
/// `orientation` は Exif の1から8の値で、それ以外は向きを変えない。
pub fn upright(orientation: i32, width: f64, height: f64) -> [f64; 6] {
	match orientation {
		// 左右の反転。
		2 => [-1.0, 0.0, 0.0, 1.0, width, 0.0],
		// 180度の回転。
		3 => [-1.0, 0.0, 0.0, -1.0, width, height],
		// 上下の反転。
		4 => [1.0, 0.0, 0.0, -1.0, 0.0, height],
		// 左上と右下を結ぶ線での反転。
		5 => [0.0, -1.0, -1.0, 0.0, height, width],
		// 右回りに90度。
		6 => [0.0, -1.0, 1.0, 0.0, 0.0, width],
		// 右上と左下を結ぶ線での反転。
		7 => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
		// 左回りに90度。
		8 => [0.0, 1.0, -1.0, 0.0, height, 0.0],
		_ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
	}
}
