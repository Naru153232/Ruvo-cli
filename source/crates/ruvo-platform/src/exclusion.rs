//! 文章の行が避ける範囲。CSS の `float` の回り込みに使う。

/// 計算の誤差で、触れているだけの範囲を避けないようにする。
const TOLERANCE: f32 = 0.01;

/// 段落の上端から見た縦の範囲と、その間に左右の端から空ける幅。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Exclusion {
	pub top: f32,
	pub bottom: f32,
	/// 左端から空ける幅。
	pub left: f32,
	/// 右端から空ける幅。
	pub right: f32,
}

/// 行を置ける横の範囲。空ける幅が全体を超えると、`end` が `start` より小さくなる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineBand {
	pub start: f32,
	pub end: f32,
}

impl LineBand {
	/// 上端が `top` で高さが `height` の行を置ける範囲を返す。`width` は段落の幅。
	pub fn new(exclusions: &[Exclusion], width: f32, top: f32, height: f32) -> Self {
		// 高さのない行も、上端のある所では範囲を避ける。
		let bottom = (top + height).max(top + TOLERANCE * 2.0) - TOLERANCE;
		let mut band = Self {
			start: 0.0,
			end: width,
		};

		for item in exclusions {
			if item.bottom > top + TOLERANCE && item.top < bottom {
				band.start = band.start.max(item.left);
				band.end = band.end.min(width - item.right);
			}
		}

		band
	}

	/// 使える幅を返す。
	pub fn width(self) -> f32 {
		(self.end - self.start).max(0.0)
	}

	/// 幅 `size` のものが収まるかを返す。
	pub fn fits(self, size: f32) -> bool {
		size <= self.end - self.start + TOLERANCE
	}

	/// `other` より狭い側があるかを返す。
	pub fn is_narrower(self, other: Self) -> bool {
		self.start > other.start || self.end < other.end
	}

	/// 避けた範囲があるかを返す。`width` は段落の幅。
	pub fn is_limited(self, width: f32) -> bool {
		self.start > 0.0 || self.end < width
	}
}

/// `top` より下で、避ける範囲が次に終わる位置を返す。
pub fn next_opening(exclusions: &[Exclusion], top: f32) -> Option<f32> {
	(exclusions.iter())
		.map(|item| item.bottom)
		.filter(|bottom| *bottom > top + TOLERANCE)
		.reduce(f32::min)
}
