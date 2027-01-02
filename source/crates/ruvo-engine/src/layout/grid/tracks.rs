//! Gridの列か行の大きさを、子が必要とする大きさと余りから決める。
//!
//! 手順は CSS Grid Layout の「Track Sizing Algorithm」に従う。

use super::placement::Span;
use crate::css::grid::{Breadth, TrackSize};

/// 計算中の列か行。
#[derive(Debug, Clone, Copy)]
pub struct Track {
	min: Breadth,
	max: Breadth,
	/// `fit-content()` の上限。
	limit: f32,
	/// いまの大きさ。
	pub base: f32,
	/// 余りを使って広げられる大きさ。
	growth: f32,
	/// 中身に合わせて `growth` を決めた直後で、まだ広げてよいか。
	growable: bool,
	/// 子がないので消した列か行。前後の間隔も1つにまとまる。
	pub collapsed: bool,
}

/// 1つの子が、並べる方向に必要とする大きさ。
#[derive(Debug, Clone, Copy, Default)]
pub struct Need {
	pub span: Span,
	/// これより小さくできない大きさ。
	pub minimum: f32,
	pub min_content: f32,
	pub max_content: f32,
}

/// 使える大きさ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Space {
	Definite(f32),
	/// できるだけ小さくする。
	MinContent,
	/// 中身に合わせ、合計をこの範囲に収める。
	MaxContent {
		min: f32,
		max: f32,
	},
}

/// 広げる大きさを決める段階。
#[derive(Clone, Copy, PartialEq)]
enum Phase {
	Minimum,
	MinContent,
	MaxContent,
}

impl Track {
	/// 割合を解いて作る。基準の大きさが決まらない割合は `auto` にする。
	pub fn new(size: &TrackSize, available: Option<f32>) -> Self {
		let resolve = |breadth: Breadth| match breadth {
			Breadth::Fixed(length) => (length.resolve_maybe(available))
				.map_or(Breadth::Auto, |px| {
					Breadth::Fixed(crate::css::value::Length::px(px.max(0.0)))
				}),
			other => other,
		};
		let (min, max) = (resolve(size.min), resolve(size.max));
		let base = fixed(min).unwrap_or(0.0);
		let limit = size.limit.and_then(|limit| limit.resolve_maybe(available));

		Self {
			min,
			max,
			limit: limit.unwrap_or(f32::INFINITY).max(0.0),
			base,
			growth: fixed(max).unwrap_or(f32::INFINITY).max(base),
			growable: false,
			collapsed: false,
		}
	}

	/// 子のない列か行を消す。
	pub fn collapse(&mut self) {
		*self = Self {
			collapsed: true,
			..Self::new(&TrackSize::same(Breadth::Fixed(Default::default())), None)
		};
	}

	/// 中身を調べないと最小が決まらないかを返す。
	pub fn has_intrinsic_min(&self) -> bool {
		fixed(self.min).is_none()
	}

	/// 折り返さない中身の大きさを使うかを返す。
	pub fn needs_max_content(&self) -> bool {
		self.min == Breadth::MaxContent || matches!(self.max, Breadth::MaxContent | Breadth::Auto)
	}

	/// 中身を調べないと最大が決まらないかを返す。`fr` は含まない。
	pub fn has_intrinsic_max(&self) -> bool {
		self.flex().is_none() && fixed(self.max).is_none()
	}

	/// `auto` の最小を持つかを返す。
	pub fn has_auto_min(&self) -> bool {
		self.min == Breadth::Auto
	}

	/// `fr` の比を返す。
	pub fn flex(&self) -> Option<f32> {
		match self.max {
			Breadth::Flex(factor) => Some(factor),
			_ => None,
		}
	}

	/// `growth` が中身に従って伸びている途中かを返す。
	fn is_unlimited(&self) -> bool {
		self.growth.is_infinite() || self.growable
	}
}

/// 固定の長さならピクセルを返す。割合は解いた後なので残っていない。
fn fixed(breadth: Breadth) -> Option<f32> {
	match breadth {
		Breadth::Fixed(length) => Some(length.px),
		_ => None,
	}
}

/// 間隔の合計を返す。
pub fn gaps(tracks: &[Track], gap: f32) -> f32 {
	let count = tracks.iter().filter(|track| !track.collapsed).count();

	gap * count.saturating_sub(1) as f32
}

/// 大きさと間隔の合計を返す。
pub fn total(tracks: &[Track], gap: f32) -> f32 {
	tracks.iter().map(|track| track.base).sum::<f32>() + gaps(tracks, gap)
}

/// すべての最大が固定なら、その合計を返す。1つでも中身や余りに従うなら無限大を返す。
pub fn fixed_total(tracks: &[Track], gap: f32) -> f32 {
	let total: Option<f32> = tracks.iter().map(|track| fixed(track.max)).sum();

	total.map_or(f32::INFINITY, |total| total + gaps(tracks, gap))
}

/// `extra` を重みの比で分け、それぞれの上限で止める。`(上限, 重み)` ごとの取り分と残りを返す。
fn share(extra: f32, slots: &[(f32, f32)]) -> (Vec<f32>, f32) {
	let mut given = vec![0.0; slots.len()];
	let mut order: Vec<usize> = (0..slots.len()).filter(|i| slots[*i].1 > 0.0).collect();
	// 上限に早く届くものから順に決めると、残りを1回ずつ分け直すだけで済む。
	let ratio = |index: usize| slots[index].0 / slots[index].1;

	crate::sort::by(&mut order, |a, b| ratio(*a).total_cmp(&ratio(*b)));
	// 引き算で求めると、極端に違う重みで0になりうる。後ろから足して、残りの重みを正しく保つ。
	let mut weights: Vec<f64> = order.iter().map(|index| slots[*index].1.into()).collect();

	for at in (1..weights.len()).rev() {
		weights[at - 1] += weights[at];
	}

	let mut rest = f64::from(extra);

	for (index, weight) in order.into_iter().zip(weights) {
		let (cap, own) = slots[index];
		let part = ((rest * f64::from(own) / weight) as f32).min(cap).max(0.0);

		given[index] = part;
		rest = (rest - f64::from(part)).max(0.0);
	}

	(given, rest as f32)
}

/// 列か行の大きさを決める。`stretch` なら、最後に残った余りを `auto` の列や行に分ける。
pub fn size_tracks(
	tracks: &mut [Track],
	needs: &mut [Need],
	gap: f32,
	space: Space,
	stretch: bool,
) {
	grow_for_content(tracks, needs, gap);
	let intrinsic = tracks.to_vec();
	let mut space = space;

	expand(tracks, needs, gap, space);

	// 合計が範囲を外れるときは、範囲の端の大きさに決まったものとして配り直す。
	if let Space::MaxContent { min, max } = space {
		let sum = total(tracks, gap);
		let limited = sum.min(max).max(min);

		if limited != sum {
			tracks.copy_from_slice(&intrinsic);
			space = Space::Definite(limited);
			expand(tracks, needs, gap, space);
		}
	}

	let (Space::Definite(size), true) = (space, stretch) else {
		return;
	};
	let free = size - total(tracks, gap);
	let count = tracks
		.iter()
		.filter(|track| track.max == Breadth::Auto)
		.count();

	if free > 0.0 && count > 0 {
		for track in tracks.iter_mut().filter(|track| track.max == Breadth::Auto) {
			track.base += free / count as f32;
		}
	}
}

/// 子の中身が収まるように広げる。
fn grow_for_content(tracks: &mut [Track], needs: &mut [Need], gap: f32) {
	let crosses_flex =
		|tracks: &[Track], need: &Need| tracks[range(need)].iter().any(|t| t.flex().is_some());
	// 少ない列にまたがる子から順に、`fr` にまたがる子は最後に、同じ条件の子はまとめて調べる。
	let key = |tracks: &[Track], need: &Need| match crosses_flex(tracks, need) {
		true => (true, 0),
		false => (false, need.span.len),
	};

	crate::sort::by_key(needs, |need| key(tracks, need));
	let mut start = 0;

	while start < needs.len() {
		let group = key(tracks, &needs[start]);
		let len = needs[start..]
			.iter()
			.take_while(|need| key(tracks, need) == group)
			.count();
		let members = &needs[start..start + len];

		for phase in [Phase::Minimum, Phase::MinContent, Phase::MaxContent] {
			grow_bases(tracks, members, gap, (phase, group.0));
		}

		if !group.0 {
			grow_limits(tracks, members, gap, Phase::MinContent);
			grow_limits(tracks, members, gap, Phase::MaxContent);
		}

		start += len;
	}

	for track in tracks {
		track.growable = false;

		if track.growth.is_infinite() {
			track.growth = track.base;
		}
	}
}

/// 子がまたがる範囲を返す。
fn range(need: &Need) -> std::ops::Range<usize> {
	need.span.start..need.span.end()
}

/// 子たちがまたがる範囲をすべて含む範囲を返す。
fn bounds(needs: &[Need]) -> std::ops::Range<usize> {
	let start = needs.iter().map(|need| need.span.start).min();
	let end = needs.iter().map(|need| need.span.end()).max();

	start.unwrap_or(0)..end.unwrap_or(0)
}

/// 足りない大きさを `targets` に分ける。`fr` には比で、それ以外には等しく分ける。
fn spread(tracks: &[Track], targets: &[usize], extra: f32, phase: Phase) -> Vec<f32> {
	let factors: f32 = targets
		.iter()
		.filter_map(|index| tracks[*index].flex())
		.sum();
	let weight = |index: usize| match tracks[index].flex() {
		Some(factor) if factors > 0.0 => factor,
		_ => 1.0,
	};
	let slots: Vec<(f32, f32)> = (targets.iter())
		.map(|index| {
			let track = &tracks[*index];
			let room = track.growth.min(track.limit.max(track.base)) - track.base;

			(room, weight(*index))
		})
		.collect();
	let (mut given, rest) = share(extra, &slots);

	if rest > 0.0 {
		// 上限を超えて広げるときは、最大も中身に従うものを優先する。
		let open = |index: &usize| match phase {
			Phase::MaxContent => tracks[*index].needs_max_content(),
			_ => tracks[*index].has_intrinsic_max(),
		};
		let any = targets.iter().any(open);
		let slots: Vec<(f32, f32)> = (targets.iter())
			.map(|index| {
				let used = !any || open(index);

				(f32::INFINITY, if used { weight(*index) } else { 0.0 })
			})
			.collect();
		let more = share(rest, &slots).0;

		given
			.iter_mut()
			.zip(more)
			.for_each(|(given, more)| *given += more);
	}

	given
}

/// 1つの段階で、最小の側が中身に従うものの大きさを広げる。
fn grow_bases(tracks: &mut [Track], needs: &[Need], gap: f32, (phase, flexible): (Phase, bool)) {
	let affected = |track: &Track| {
		(!flexible || track.flex().is_some())
			&& match phase {
				Phase::Minimum => track.has_intrinsic_min(),
				Phase::MinContent => matches!(track.min, Breadth::MinContent | Breadth::MaxContent),
				Phase::MaxContent => track.min == Breadth::MaxContent,
			}
	};
	let bounds = bounds(needs);
	let mut planned = vec![0.0_f32; bounds.len()];

	for need in needs {
		let range = range(need);
		let own = &tracks[range.clone()];
		let targets: Vec<usize> = range.filter(|index| affected(&tracks[*index])).collect();

		if targets.is_empty() {
			continue;
		}

		let size = match phase {
			Phase::Minimum => need.minimum,
			Phase::MinContent => need.min_content,
			Phase::MaxContent => need.max_content,
		};
		let extra = size - total(own, gap);

		if extra <= 0.0 {
			continue;
		}

		let given = spread(tracks, &targets, extra, phase);

		for (index, given) in targets.iter().zip(given) {
			let planned = &mut planned[*index - bounds.start];

			*planned = planned.max(given);
		}
	}

	for (track, planned) in tracks[bounds].iter_mut().zip(planned) {
		track.base += planned;
		track.growth = track.growth.max(track.base);
	}
}

/// 1つの段階で、最大の側が中身に従うものの、広げられる大きさを決める。
fn grow_limits(tracks: &mut [Track], needs: &[Need], gap: f32, phase: Phase) {
	let affected = |track: &Track| match phase {
		Phase::MaxContent => matches!(track.max, Breadth::Auto | Breadth::MaxContent),
		_ => track.has_intrinsic_max(),
	};
	let bounds = bounds(needs);
	let mut planned = vec![None::<f32>; bounds.len()];

	for need in needs {
		let own = &tracks[range(need)];
		let targets: Vec<usize> = range(need)
			.filter(|index| affected(&tracks[*index]))
			.collect();
		let current = |track: &Track| match track.growth.is_finite() {
			true => track.growth,
			false => track.base,
		};
		let size = match phase {
			Phase::MaxContent => need.max_content,
			_ => need.min_content,
		};
		let extra = size - own.iter().map(current).sum::<f32>() - gaps(own, gap);
		let any = targets.iter().any(|index| tracks[*index].is_unlimited());
		let slots: Vec<(f32, f32)> = (targets.iter())
			.map(|index| {
				let used = !any || tracks[*index].is_unlimited();
				// `fit-content()` の上限で止めた分は、他の列や行に配り直す。
				let room = (tracks[*index].limit - current(&tracks[*index])).max(0.0);

				(room, if used { 1.0 } else { 0.0 })
			})
			.collect();

		for (index, given) in targets.iter().zip(share(extra.max(0.0), &slots).0) {
			let planned = &mut planned[*index - bounds.start];

			*planned = Some(planned.unwrap_or(0.0).max(given));
		}
	}

	for (track, planned) in tracks[bounds].iter_mut().zip(planned) {
		let Some(planned) = planned else {
			continue;
		};
		let was_infinite = track.growth.is_infinite();
		let from = if was_infinite {
			track.base
		} else {
			track.growth
		};

		track.growth = (from + planned).min(track.limit).max(track.base);
		track.growable = phase == Phase::MinContent && was_infinite;
	}
}

/// 余りを、広げられる列や行、次に `fr` に配る。
fn expand(tracks: &mut [Track], needs: &[Need], gap: f32, space: Space) {
	match space {
		Space::Definite(size) => {
			let free = size - total(tracks, gap);

			if free > 0.0 {
				let slots: Vec<(f32, f32)> = tracks
					.iter()
					.map(|track| (track.growth - track.base, 1.0))
					.collect();
				let (given, _) = share(free, &slots);

				tracks
					.iter_mut()
					.zip(given)
					.for_each(|(track, given)| track.base += given);
			}
		}
		Space::MinContent => return,
		Space::MaxContent { .. } => tracks
			.iter_mut()
			.for_each(|track| track.base = track.growth),
	}

	if tracks.iter().all(|track| track.flex().is_none()) {
		return;
	}

	let unit = match space {
		Space::Definite(size) => flex_unit(tracks, size - gaps(tracks, gap)),
		_ => {
			let own = tracks
				.iter()
				.filter_map(|track| Some(f64::from(track.base / track.flex()?.max(1.0))));
			let crossing = needs.iter().map(|need| {
				let own = &tracks[range(need)];

				match own.iter().any(|track| track.flex().is_some()) {
					true => flex_unit(own, need.max_content - gaps(own, gap)),
					false => 0.0,
				}
			});

			own.chain(crossing).fold(0.0, f64::max)
		}
	};

	for track in tracks {
		if let Some(factor) = track.flex() {
			track.base = track.base.max((unit * f64::from(factor)) as f32);
		}
	}
}

/// `size` を埋めるときの、1frの大きさを返す。中身の方が大きい列や行は、固定の大きさとみなす。
fn flex_unit(tracks: &[Track], size: f32) -> f64 {
	let flexible = tracks
		.iter()
		.filter_map(|track| Some((track.base, track.flex()?)));
	let mut flexible: Vec<(f32, f32)> = flexible.collect();
	let mut rest = f64::from(size);
	let fixed = tracks.iter().filter(|track| track.flex().is_none());

	rest -= fixed.map(|track| f64::from(track.base)).sum::<f64>();
	let ratio = |(base, factor): &(f32, f32)| match (*base > 0.0, *factor > 0.0) {
		(true, true) => f64::from(*base) / f64::from(*factor),
		(true, false) => f64::INFINITY,
		_ => 0.0,
	};

	crate::sort::by(&mut flexible, |a, b| ratio(b).total_cmp(&ratio(a)));
	let mut factors: f64 = (flexible.iter())
		.map(|(_, factor)| f64::from(*factor))
		.sum();

	for item in &flexible {
		// 合計が1未満なら、余りの一部だけを使う。
		let unit = rest / factors.max(1.0);

		if ratio(item) <= unit {
			return unit.max(0.0);
		}

		rest -= f64::from(item.0);
		factors -= f64::from(item.1);
	}

	0.0
}
