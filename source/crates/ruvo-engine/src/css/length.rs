//! 計算済みの長さ。割合の基準がわかるまで解けない `min()` なども、そのまま持つ。

/// 長さと割合の和。`calc(100% - 20px)` は `px: -20, percent: 1` になる。
///
/// `min(100%, 600px)` のように基準の大きさで選ぶ側が変わる値は、`bends` に折れ目を持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Length {
	/// 基準が0のときの長さ。
	pub px: f32,
	/// 最初の折れ目までの割合。
	pub percent: f32,
	bends: [Bend; MAX_BENDS],
}

/// 基準の大きさが `at` を超えたところから、割合が `percent` に変わる。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bend {
	at: f32,
	percent: f32,
}

/// 折れ目の上限。`clamp()` に必要な2つ。
const MAX_BENDS: usize = 2;
/// 使っていない折れ目。
const UNUSED: Bend = Bend {
	at: f32::INFINITY,
	percent: 0.0,
};
/// 長さの大きさの上限。ブラウザと同じくらいにし、配置の途中で無限大になるのを防ぐ。
const LIMIT: f32 = 33_554_428.0;

impl Default for Length {
	/// 長さ0を返す。
	fn default() -> Self {
		Self::ZERO
	}
}

impl Length {
	pub const ZERO: Self = Self::px(0.0);

	/// ピクセルだけの長さを作る。
	pub const fn px(px: f32) -> Self {
		Self::linear(px, 0.0)
	}

	/// 割合だけの長さを作る。1が100%を表す。
	pub const fn percent(percent: f32) -> Self {
		Self::linear(0.0, percent)
	}

	/// ピクセルと割合の和を作る。
	pub const fn linear(px: f32, percent: f32) -> Self {
		Self {
			px,
			percent,
			bends: [UNUSED; MAX_BENDS],
		}
	}

	/// 割合の基準によって値が変わるかを返す。
	pub fn has_percent(self) -> bool {
		self.percent != 0.0 || self.is_bent()
	}

	/// 折れ目があるかを返す。
	fn is_bent(self) -> bool {
		self.bends[0].at.is_finite()
	}

	/// 割合の基準を与えてピクセルにする。
	pub fn resolve(self, base: f32) -> f32 {
		self.at(base).clamp(-LIMIT, LIMIT)
	}

	/// 大きさを制限せずに、割合の基準での値を求める。
	fn at(self, base: f32) -> f32 {
		let [first, second] = self.bends;

		if base <= first.at {
			return self.px + self.percent * base;
		}

		let value = self.px + self.percent * first.at;

		if base <= second.at {
			return value + first.percent * (base - first.at);
		}

		value + first.percent * (second.at - first.at) + second.percent * (base - second.at)
	}

	/// 基準が決まっていないとき、割合を含む長さは `None` にする。
	pub fn resolve_maybe(self, base: Option<f32>) -> Option<f32> {
		match base {
			Some(base) => Some(self.resolve(base)),
			None if !self.has_percent() => Some(self.resolve(0.0)),
			None => None,
		}
	}

	/// 扱える大きさに収める。数でなければ0にする。
	pub(super) fn limited(mut self) -> Self {
		let limit = |value: f32| match value.is_nan() {
			true => 0.0,
			false => value.clamp(-LIMIT, LIMIT),
		};

		self.px = limit(self.px);
		self.percent = limit(self.percent);

		for bend in &mut self.bends {
			bend.percent = limit(bend.percent);
		}

		self
	}

	/// 定数倍する。
	pub(super) fn scale(self, by: f32) -> Self {
		if by == 0.0 {
			return Self::ZERO;
		}

		Self {
			px: self.px * by,
			percent: self.percent * by,
			bends: self.bends.map(|bend| Bend {
				percent: bend.percent * by,
				..bend
			}),
		}
	}

	/// 2つを足す。折れ目が多すぎれば `None`。
	pub(super) fn add(self, other: Self) -> Option<Self> {
		if !self.is_bent() && !other.is_bent() {
			return Some(Self::linear(
				self.px + other.px,
				self.percent + other.percent,
			));
		}

		Self::from_segments(self.px + other.px, &points(self, other), |base| {
			self.slope(base) + other.slope(base)
		})
	}

	/// 2つの小さい方を、基準の大きさごとに選ぶ。折れ目が多すぎれば `None`。
	pub(super) fn min(self, other: Self) -> Option<Self> {
		Self::choose(self, other, |a, b| a <= b)
	}

	/// 2つの大きい方を、基準の大きさごとに選ぶ。折れ目が多すぎれば `None`。
	pub(super) fn max(self, other: Self) -> Option<Self> {
		Self::choose(self, other, |a, b| a >= b)
	}

	/// 基準の大きさごとに、`is_first` が真なら `a`、偽なら `b` を選ぶ。
	fn choose(a: Self, b: Self, is_first: fn(f32, f32) -> bool) -> Option<Self> {
		let mut at = points(a, b);
		let known = at.clone();

		// 折れ目の間で2つの大小が入れ替わる点も、新しい折れ目になる。
		for (index, start) in known.iter().enumerate() {
			let end = known.get(index + 1).copied().unwrap_or(f32::INFINITY);
			let middle = between(*start, end);
			let closing = b.slope(middle) - a.slope(middle);
			let cross = start + (a.at(*start) - b.at(*start)) / closing;

			if cross.is_finite() && cross > *start && cross < end {
				at.push(cross);
			}
		}

		crate::sort::by(&mut at, f32::total_cmp);
		let start = if is_first(a.px, b.px) { a.px } else { b.px };

		Self::from_segments(start, &at, |base| match is_first(a.at(base), b.at(base)) {
			true => a.slope(base),
			false => b.slope(base),
		})
	}

	/// 基準の大きさが `base` のときに効く割合を返す。
	fn slope(self, base: f32) -> f32 {
		let [first, second] = self.bends;

		match base {
			base if base <= first.at => self.percent,
			base if base <= second.at => first.percent,
			_ => second.percent,
		}
	}

	/// 0から始まる昇順の点と、点の間の割合から作る。同じ割合が続く区間は1つにまとめる。
	fn from_segments(px: f32, points: &[f32], slope: impl Fn(f32) -> f32) -> Option<Self> {
		let mut percents = points.iter().enumerate().map(|(index, start)| {
			let end = points.get(index + 1).copied().unwrap_or(f32::INFINITY);

			(*start, slope(between(*start, end)))
		});
		let (_, mut last) = percents.next()?;
		let mut length = Self::linear(px, last);
		let mut used = 0;

		for (at, percent) in percents {
			if percent != last {
				*length.bends.get_mut(used)? = Bend { at, percent };
				(last, used) = (percent, used + 1);
			}
		}

		Some(length)
	}

	/// 2つの間を返す。途中の折れ目が多すぎれば、近い方にする。
	pub fn mix(self, other: Self, t: f32) -> Self {
		if !self.is_bent() && !other.is_bent() {
			let lerp = |a: f32, b: f32| a + (b - a) * t;

			return Self::linear(lerp(self.px, other.px), lerp(self.percent, other.percent));
		}

		let nearest = if t < 0.5 { self } else { other };

		self.scale(1.0 - t).add(other.scale(t)).unwrap_or(nearest)
	}
}

/// 0と、2つの折れ目の位置を昇順に返す。
fn points(a: Length, b: Length) -> Vec<f32> {
	let bends = a.bends.iter().chain(&b.bends).map(|bend| bend.at);
	let mut points: Vec<f32> = std::iter::once(0.0)
		.chain(bends.filter(|at| at.is_finite()))
		.collect();

	crate::sort::by(&mut points, f32::total_cmp);
	points.dedup();
	points
}

/// 区間の中の1点を返す。終わりのない区間では、始まりより十分に先の点にする。
fn between(start: f32, end: f32) -> f32 {
	match end.is_finite() {
		true => start + (end - start) / 2.0,
		false => start * 2.0 + 1.0,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 折れ目のある計算が、基準ごとに計算し直した値と同じになることを確認する。
	#[test]
	fn bent_lengths_match_pointwise_math() {
		let px = Length::px;
		let percent = Length::percent;
		let clamp = percent(0.5).min(px(70.0)).unwrap().max(px(20.0)).unwrap();
		let mixed = Length::linear(-10.0, 1.0).min(px(60.0)).unwrap();

		for base in [0.0, 5.0, 40.0, 41.0, 69.0, 70.0, 140.0, 1000.0] {
			let clamped = (base * 0.5_f32).clamp(20.0, 70.0);
			let limited = (base - 10.0).min(60.0);
			let sum = clamp.add(Length::linear(3.0, 0.25)).unwrap();
			let halfway = percent(1.0).mix(clamp, 0.5);

			assert_eq!(clamp.resolve(base), clamped, "{base}");
			assert_eq!(mixed.resolve(base), limited, "{base}");
			assert_eq!(clamp.scale(-2.0).resolve(base), clamped * -2.0);
			assert_eq!(sum.resolve(base), clamped + 3.0 + base * 0.25);
			assert_eq!(halfway.resolve(base), (base + clamped) / 2.0);
		}
	}

	/// 結果が1本の直線なら、折れ目を残さないことを確認する。
	#[test]
	fn useless_bends_are_dropped() {
		let half = Length::percent(0.5);

		assert_eq!(half.min(Length::percent(1.0)), Some(half));
		assert_eq!(half.max(Length::px(-5.0)), Some(half));
		assert_eq!(Length::px(3.0).min(Length::px(5.0)), Some(Length::px(3.0)));
		assert!(half.min(Length::px(5.0)).unwrap().has_percent());
		assert_eq!(half.min(Length::px(5.0)).unwrap().resolve_maybe(None), None);
	}

	/// 極端な値でも、結果が有限に収まることを確認する。
	#[test]
	fn huge_values_stay_finite() {
		let huge = Length::linear(f32::INFINITY, f32::NAN).limited();

		assert_eq!(huge, Length::px(LIMIT));
		assert_eq!(Length::percent(1e30).limited().resolve(1e30), LIMIT);
	}
}
