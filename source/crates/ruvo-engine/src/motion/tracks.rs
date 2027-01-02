//! キーフレームを、実際に指定のあるプロパティごとの時刻と値に直して保持する。
//! 指定のないプロパティと各時刻の完全なスタイルは、再生中に持ち続けない。

use super::{Easing, PROPERTIES, Style, Value, Values, ease, mix};

/// 同じプロパティの値。解析時の時刻順、同じ時刻なら記述順を保つ。
struct Track {
	index: usize,
	values: Vec<(f32, Value)>,
}

/// スタイルへ適用する順に並べたプロパティ。
#[derive(Default)]
pub(crate) struct Tracks(Vec<Track>);

impl Tracks {
	/// フレームを読み終えたところで、その位置に書かれたプロパティだけを取り出す。
	pub fn record(&mut self, at: f32, style: &Style, written: impl Fn(&str) -> bool) {
		for (index, property) in PROPERTIES.iter().enumerate() {
			if !written(property.name) {
				continue;
			}

			let slot = self.0.partition_point(|track| track.index < index);

			if self.0.get(slot).is_none_or(|track| track.index != index) {
				self.0.insert(
					slot,
					Track {
						index,
						values: Vec::with_capacity(2),
					},
				);
			}

			self.0[slot].values.push((at, (property.get)(style)));
		}
	}

	/// 現在位置の両側にある指定を探す。始点か終点を省いた場合だけ基準スタイルから補う。
	pub(super) fn sample(&self, values: &mut Values, base: &Style, progress: f32, easing: &Easing) {
		for track in &self.0 {
			let property = &PROPERTIES[track.index];
			let at = track.values.partition_point(|(time, _)| *time <= progress);
			let (before, after) = track.values.split_at(at);
			let fallback;
			let ((start, from), (end, to)) = match (before.last(), after.first()) {
				(Some(a), Some(b)) => (a, b),
				(None, Some(b)) => {
					fallback = (0.0, (property.get)(base));
					(&fallback, b)
				}
				(Some(a), None) => {
					fallback = (1.0, (property.get)(base));
					(a, &fallback)
				}
				(None, None) => continue,
			};
			let local = match end > start {
				true => ((progress - start) / (end - start)).clamp(0.0, 1.0),
				false => 0.0,
			};
			let eased = ease(easing.clone(), local);
			let discrete = || {
				if eased < 0.5 {
					from.clone()
				} else {
					to.clone()
				}
			};

			values.set(
				track.index,
				mix(from, to, eased).unwrap_or_else(discrete),
			);
		}
	}
}

#[cfg(test)]
mod tests {
	use std::rc::Rc;

	use super::*;
	use crate::motion::Drawn;

	/// 端点は今の基準値で補い、同時刻の指定は直前から最初の値へ、以後は最後の値から進む。
	#[test]
	fn missing_endpoints_and_duplicate_times_keep_their_order() {
		let mut tracks = Tracks::default();
		let mut frame = Style::default();

		tracks.record(0.25, &frame, |name| name == "background-color");
		frame.paint.opacity = 0.25;
		tracks.record(0.5, &frame, |name| name == "opacity");
		frame.paint.opacity = 0.75;
		tracks.record(0.5, &frame, |name| name == "opacity");
		tracks.record(0.75, &frame, |name| name == "background-color");

		assert_eq!(tracks.0.len(), 2);

		let mut base = Style::default();
		let opacity = |base: &Style, at: f32| {
			let (base, mut slot) = (Rc::new(base.clone()), None);
			let mut values = Values::default();

			tracks.sample(&mut values, &base, at, &Easing::Linear);
			Drawn::style(&mut slot, &base, values, false).paint.opacity
		};

		for (at, expected) in [
			(0.0, 1.0),
			(0.25, 0.625),
			(0.5, 0.75),
			(0.75, 0.875),
			(1.0, 1.0),
		] {
			assert_eq!(opacity(&base, at), expected);
		}

		base.paint.opacity = 0.0;
		assert_eq!(opacity(&base, 0.75), 0.375);
	}
}
