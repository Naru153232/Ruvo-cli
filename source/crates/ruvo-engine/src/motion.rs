//! `transition` と `animation`。時刻から、いま見せるスタイルを作る。

mod drawn;
mod events;
mod matrix;
pub(crate) mod property;
mod tracks;

use std::rc::Rc;

use ruvo_platform::{Point, Time};

pub(crate) use drawn::Next;
use drawn::{Drawn, Values};
pub(crate) use events::{Changes, MotionEvents};
pub use matrix::mix_matrix;
pub use property::{PROPERTIES, covers};
use property::{Value, mix};
pub(crate) use tracks::Tracks;

use crate::css::style::{AnimationSpec, Easing, Jump, Style, Timing, TransformOp};
use crate::css::value::Length;

/// 動きのない要素や文字列には、2つの一覧の領域を持たせない。
#[derive(Default)]
pub struct NodeMotion {
	active: Option<Box<Active>>,
}

/// 一時停止や `forwards` のため、進めていない動きも値を使う間は残す。
#[derive(Default)]
struct Active {
	transitions: Vec<Running>,
	animations: Vec<Playing>,
	/// 進めている間だけ持つ、直前に見せたスタイル。
	drawn: Option<Drawn>,
}

/// 進行中の遷移。
struct Running {
	/// [`PROPERTIES`] の中の番号。
	property: usize,
	from: Value,
	to: Value,
	start: Time,
	timing: Timing,
	/// 逆向きにしたときに戻る値。逆向きにした遷移では、元の遷移の行き先になる。
	origin: Value,
	/// 逆向きにして縮めた長さの割合。縮めていなければ1。
	shortening: f32,
}

/// 再生中のアニメーション。
struct Playing {
	spec: AnimationSpec,
	/// 始めた時刻。止めていた間の分だけ後ろへずらす。
	start: Time,
	/// 止めている間は、止めた時刻。動きの軽減で始まりの状態に止めた、無限の繰り返しも含む。
	held: Option<Time>,
	/// 最終位置を保つ間も、終了を知らせるのは一度だけ。
	finished: bool,
	/// もう値を使わなくなったら空にする。
	tracks: Tracks,
}

/// 進み具合。
enum Progress {
	Before,
	Active(f32),
	After,
}

impl NodeMotion {
	/// 並べ替えは元へ戻る動きではないため、遷移の反転で時間を短くしない。
	pub(crate) fn settle_row(
		&mut self,
		base: &Style,
		shown: &Style,
		offset: Point,
		now: Time,
		changes: &mut Changes,
	) -> bool {
		let mut specs = base.motion.transitions.iter().rev();
		let Some(spec) = specs.find(|spec| covers(&spec.property, "transform")) else {
			return false;
		};

		if !offset.x.is_finite()
			|| !offset.y.is_finite()
			|| spec.timing.duration + spec.timing.delay <= 0.0
		{
			return false;
		}

		let index = PROPERTIES
			.iter()
			.position(|p| p.name == "transform")
			.expect("変形");
		let transitions = &mut self.active.get_or_insert_default().transitions;

		if let Some(at) = transitions.iter().position(|item| item.property == index) {
			changes.transition(&transitions.swap_remove(at), Some(now));
		}

		let mut ops = shown.paint.transform.clone();

		// 奥行きや回転などはそのまま引き継ぎ、再配置による差だけを外側に足す。
		if let [TransformOp::Translate(x, y, z)] = ops.as_mut_slice() {
			x.px += offset.x;
			y.px += offset.y;
			if *x == Length::ZERO && *y == Length::ZERO && *z == 0.0 {
				ops.clear();
			}
		} else if offset != Point::default() {
			ops.insert(
				0,
				TransformOp::Translate(Length::px(offset.x), Length::px(offset.y), 0.0),
			);
		}

		if ops != base.paint.transform {
			let from = Value::Transform(ops);

			transitions.push(Running {
				property: index,
				origin: from.clone(),
				from,
				to: (PROPERTIES[index].get)(base),
				start: now,
				timing: spec.timing.clone(),
				shortening: 1.0,
			});
		}
		true
	}

	/// 動いているものがあるかを返す。
	pub fn is_active(&self) -> bool {
		self.active
			.as_ref()
			.is_some_and(|active| !active.transitions.is_empty() || !active.animations.is_empty())
	}

	/// 非表示になった要素の動きを、停止中のものも含めて取り消す。
	pub(crate) fn cancel(&mut self, now: Time, changes: &mut Changes) {
		if let Some(active) = self.active.take() {
			for running in &active.transitions {
				changes.transition(running, Some(now));
			}

			for playing in &active.animations {
				changes.animation(playing, Some(now));
			}
		}
	}

	/// 動きの軽減では、進行中と始めたばかりの遷移を、次の計算で行き先まで進める。
	pub(crate) fn finish_transitions(&mut self, now: Time) {
		for running in self
			.active
			.iter_mut()
			.flat_map(|active| &mut active.transitions)
		{
			running.start = finished_start(&running.timing, 1.0, now);
		}
	}

	/// 動きの途中で使い回す領域を手放す。見せているスタイルは残す。
	pub(crate) fn release_spare_memory(&mut self) {
		if let Some(drawn) = self
			.active
			.as_mut()
			.and_then(|active| active.drawn.as_mut())
		{
			drawn.release_spare_memory();
		}
	}

	/// スタイルが `old` から `new` に変わったときに、必要な遷移を始める。
	/// `shown` は直前まで見せていたスタイル。
	pub fn start_transitions(
		&mut self,
		old: &Style,
		new: &Style,
		shown: &Style,
		now: Time,
		changes: &mut Changes,
	) {
		if new.motion.transitions.is_empty()
			&& self
				.active
				.as_ref()
				.is_none_or(|active| active.transitions.is_empty())
		{
			return;
		}

		// 値自体が変わらなくても、transition-property から外れれば遷移はそこで終わる。
		if let Some(active) = &mut self.active {
			active.transitions.retain(|running| {
				let name = PROPERTIES[running.property].name;
				let keep = new
					.motion
					.transitions
					.iter()
					.any(|spec| covers(&spec.property, name));

				if !keep {
					changes.transition(running, Some(now));
				}

				keep
			});
		}

		for (index, property) in PROPERTIES.iter().enumerate() {
			let to = (property.get)(new);

			if (property.get)(old) == to {
				continue;
			}

			let running = self.active.as_mut().and_then(|active| {
				let transitions = &mut active.transitions;
				let at = transitions.iter().position(|r| r.property == index)?;

				Some(transitions.swap_remove(at))
			});

			if let Some(previous) = &running {
				changes.transition(previous, Some(now));
			}

			// 後に書いたものを優先する。
			let mut specs = new.motion.transitions.iter().rev();
			let Some(spec) = specs.find(|spec| covers(&spec.property, property.name)) else {
				continue;
			};
			let from = (property.get)(shown);
			let mut timing = spec.timing.clone();

			if from == to || timing.duration + timing.delay <= 0.0 || mix(&from, &to, 0.5).is_none()
			{
				continue;
			}

			let mut origin = from.clone();
			let mut shortening = 1.0;

			// 途中で元に戻すときは、進んだ分だけの時間で戻す。何度戻しても、
			// 端から端までの長さに対する、進んだ割合で数える。
			if let Some(running) = running.filter(|running| running.origin == to) {
				let progress = running.progress(now) * running.shortening;

				shortening = (progress + 1.0 - running.shortening).abs().clamp(0.0, 1.0);
				timing.duration *= shortening;
				// 負の `transition-delay` は、同じ割合で縮める。
				timing.delay = timing.delay.max(timing.delay * shortening);
				origin = running.to;
			}

			// 指定だけでは確保せず、実際に変化した値から持つ。
			let transitions = &mut self.active.get_or_insert_default().transitions;

			if transitions.is_empty() {
				transitions.reserve_exact(1);
			}

			transitions.push(Running {
				property: index,
				from,
				to,
				start: now,
				timing,
				origin,
				shortening,
			});
		}
	}

	/// 再生するアニメーションを入れ替える。同じ名前のものは途中から続ける。
	///
	/// `reduced` は、動きを軽減するか。`tracks` は、名前の一致するキーフレームを値にする。
	/// 2 つ目の引数が偽なら値は使わないので、名前の有無だけを調べればよい。
	pub fn set_animations(
		&mut self,
		specs: &[AnimationSpec],
		now: Time,
		reduced: bool,
		changes: &mut Changes,
		mut tracks: impl FnMut(&str, bool) -> Option<Tracks>,
	) {
		let mut old = self
			.active
			.as_mut()
			.map(|active| std::mem::take(&mut active.animations))
			.unwrap_or_default();

		// 同名のアニメーションが複数あれば、末尾の指定から一対一で引き継ぐ。
		for spec in specs.iter().rev() {
			let previous = old
				.iter()
				.rposition(|playing| playing.spec.name == spec.name);
			let playing = Playing::new(spec, previous.map(|at| &old[at]), now, reduced);
			let Some(tracks) = tracks(&spec.name, playing.draws(now)) else {
				continue;
			};

			if let Some(at) = previous {
				old.remove(at);
			}

			let animations = &mut self.active.get_or_insert_default().animations;

			if animations.is_empty() {
				animations.reserve_exact(1);
			}

			animations.push(Playing { tracks, ..playing });
		}

		if let Some(active) = &mut self.active {
			active.animations.reverse();
		}

		for removed in &old {
			changes.animation(removed, Some(now));
		}
	}

	/// いま見せるスタイルと、次に進める時期を返す。終わった遷移は取り除く。
	/// 見た目が前と同じ間は、前と同じ領域を返す。
	pub(crate) fn sample(
		&mut self,
		base: &Rc<Style>,
		now: Time,
		changes: &mut Changes,
	) -> (Rc<Style>, Next) {
		let Some(active) = self.active.as_mut() else {
			return (base.clone(), Next::Still);
		};

		active.transitions.retain(|running| {
			let keep = now < running.begin() + f64::from(running.timing.duration);

			if !keep {
				changes.transition(running, None);
			}

			keep
		});

		if active.transitions.is_empty() && active.animations.is_empty() {
			self.active = None;
			return (base.clone(), Next::Still);
		}

		let mut values = Values::default();
		let mut next = Next::Still;

		for playing in &mut active.animations {
			next = next.sooner(playing.sample(&mut values, base, now, changes));
		}

		for transition in &active.transitions {
			let value = mix(&transition.from, &transition.to, transition.progress(now));

			if let Some(value) = value {
				values.set(transition.property, value);
			}

			next = next.sooner(match transition.begin() {
				begin if now < begin => Next::At(begin),
				_ => Next::Frame,
			});
		}

		let keeps = next == Next::Frame;

		(Drawn::style(&mut active.drawn, base, values, keeps), next)
	}
}

/// 始まるまでの時間と長さを過ぎたことになる、始めた時刻を返す。
fn finished_start(timing: &Timing, iterations: f32, now: Time) -> Time {
	// 丸めの誤差で終わりの直前に留まらないよう、少し余分に戻す。
	let length = f64::from(timing.duration) * f64::from(iterations) + 1.0;

	now - f64::from(timing.delay) - length
}

impl Running {
	/// 待ち時間が終わって動き始める時刻。
	fn begin(&self) -> Time {
		self.start + f64::from(self.timing.delay)
	}

	/// 0から1の進み具合を返す。始まる前は0。
	fn progress(&self, now: Time) -> f32 {
		// 起動から何日も経った時刻でも、引き算を倍精度で済ませてから丸める。
		let elapsed = (now - self.begin()) as f32;
		let linear = (elapsed / self.timing.duration.max(0.001)).clamp(0.0, 1.0);

		ease(self.timing.easing.clone(), linear)
	}
}

impl Playing {
	/// 同じ名前の `previous` があれば途中から、なければ `now` から始める。値はまだ入れない。
	fn new(spec: &AnimationSpec, previous: Option<&Self>, now: Time, reduced: bool) -> Self {
		let (mut start, held, finished) = previous.map_or((now, None, false), |playing| {
			(playing.start, playing.held, playing.finished)
		});

		if let Some(held) = held.filter(|_| !spec.paused) {
			start += now - held;
		}

		let mut playing = Self {
			spec: spec.clone(),
			start,
			held: spec.paused.then(|| held.unwrap_or(now)),
			finished,
			tracks: Tracks::default(),
		};

		if reduced && !spec.paused {
			playing.reduce(now);
		}

		playing
	}

	/// 動きを見せず、指定された回数を終えた状態にする。終わりのない繰り返しは始まりに止める。
	fn reduce(&mut self, now: Time) {
		if self.spec.iterations.is_finite() {
			self.start = finished_start(&self.spec.timing, self.spec.iterations, now);
		} else {
			self.start = now;
			self.held = Some(self.begin());
		}
	}

	/// 待ち時間が終わって動き始める時刻。
	fn begin(&self) -> Time {
		self.start + f64::from(self.spec.timing.delay)
	}

	/// これからキーフレームの値を使うかを返す。終わって最後の値も保たなければ使わない。
	fn draws(&self, now: Time) -> bool {
		self.spec.fill_forwards || !matches!(self.progress(now), Progress::After)
	}

	/// いまの値を `values` に入れ、次に進める時期を返す。
	fn sample(
		&mut self,
		values: &mut Values,
		base: &Style,
		now: Time,
		changes: &mut Changes,
	) -> Next {
		let phase = self.progress(now);
		let ended = matches!(phase, Progress::After);

		if ended && self.spec.iterations.is_finite() {
			changes.animation(self, None);
		}

		self.finished = ended;
		let (progress, next) = match phase {
			Progress::Before => (
				self.spec.fill_backwards.then(|| self.directed(0.0)),
				Next::At(self.begin()),
			),
			Progress::Active(progress) => (Some(progress), Next::Frame),
			Progress::After if self.spec.fill_forwards => {
				let total = f64::from(self.spec.iterations.max(0.0));

				(Some(self.directed(total)), Next::Still)
			}
			Progress::After => {
				// 名前と終わった印だけを残し、再生中にだけ使う値を手放す。
				self.tracks = Tracks::default();
				(None, Next::Still)
			}
		};

		if let Some(progress) = progress {
			self.tracks
				.sample(values, base, progress, &self.spec.timing.easing);
		}

		// 止めている間は、時刻が進んでも変わらない。
		match self.held {
			Some(_) => Next::Still,
			None => next,
		}
	}

	/// 時刻から進み具合を求める。起動から何日も経っても滑らかに動くよう、倍精度で計算する。
	fn progress(&self, now: Time) -> Progress {
		let (at, begin) = (self.held.unwrap_or(now), self.begin());
		let duration = f64::from(self.spec.timing.duration);

		// 起こしてもらう時刻と同じ計算で比べ、その時刻には必ず始める。
		if at < begin {
			return Progress::Before;
		}

		let elapsed = at - begin;

		if duration <= 0.0 || elapsed >= duration * f64::from(self.spec.iterations) {
			return Progress::After;
		}

		Progress::Active(self.directed(elapsed / duration))
	}

	/// 繰り返した回数を含む進み具合を、向きを考えた0から1の位置にする。
	fn directed(&self, total: f64) -> f32 {
		if !total.is_finite() {
			return 1.0;
		}

		let mut turn = total.floor();
		let mut position = (total - turn) as f32;

		// ちょうど終わりなら、最後の回の終わりとみなす。
		if position == 0.0 && total > 0.0 && total >= f64::from(self.spec.iterations) {
			turn -= 1.0;
			position = 1.0;
		}

		let flipped = self.spec.alternate && turn % 2.0 == 1.0;

		if flipped != self.spec.reverse {
			1.0 - position
		} else {
			position
		}
	}
}

/// 進み方の曲線を当てる。
pub fn ease(easing: Easing, t: f32) -> f32 {
	match easing {
		Easing::Linear => t,
		Easing::Points(points) => {
			// `t` 以下の最後の点から次の点へ引いた直線を使う。端の外は端の直線を延ばす。
			let after = points.partition_point(|(input, _)| *input <= t);
			let end = after.clamp(1, points.len() - 1);
			let [(x1, y1), (x2, y2)] = [points[end - 1], points[end]];

			if x2 > x1 {
				y1 + (y2 - y1) * (t - x1) / (x2 - x1)
			} else if t < x1 {
				y1
			} else {
				y2
			}
		}
		Easing::Steps(steps, jump) => {
			let steps = steps.max(1) as f32;
			// 始まりですぐ跳ぶ数と、全体で跳ぶ回数。
			let (first, jumps) = match jump {
				Jump::Start => (1.0, steps),
				Jump::End => (0.0, steps),
				Jump::None => (0.0, (steps - 1.0).max(1.0)),
				Jump::Both => (1.0, steps + 1.0),
			};

			(((t * steps).floor() + first) / jumps).min(1.0)
		}
		Easing::Bezier(x1, y1, x2, y2) => {
			if t <= 0.0 || t >= 1.0 {
				return t.clamp(0.0, 1.0);
			}

			let curve = |a: f32, b: f32, s: f32| {
				let r = 1.0 - s;

				3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
			};
			// xは単調に増えるので、二分探索で求める。
			let (mut low, mut high) = (0.0, 1.0);

			for _ in 0..20 {
				let middle = (low + high) / 2.0;

				match curve(x1, x2, middle) < t {
					true => low = middle,
					false => high = middle,
				}
			}

			curve(y1, y2, (low + high) / 2.0)
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::css::style::Transition;

	/// 透明度の遷移が時間どおりに進み、逆戻りは進んだ分だけで終わることを確認する。
	#[test]
	fn transitions_run_and_reverse() {
		let with_opacity = |opacity: f32| {
			let mut style = Style::default();

			style.paint.opacity = opacity;
			style.motion.transitions = vec![Transition {
				property: "opacity".into(),
				timing: Timing {
					duration: 100.0,
					delay: 0.0,
					easing: Easing::Linear,
				},
			}];
			Rc::new(style)
		};
		let (zero, one) = (with_opacity(0.0), with_opacity(1.0));
		let mut motion = NodeMotion::default();
		let mut changes = Changes::default();

		motion.start_transitions(&zero, &zero, &zero, 0.0, &mut changes);
		assert!(motion.active.is_none());
		motion.start_transitions(&zero, &one, &zero, 0.0, &mut changes);
		assert!(motion.is_active());
		let (shown, next) = motion.sample(&one, 25.0, &mut changes);

		assert_eq!((shown.paint.opacity, next), (0.25, Next::Frame));
		motion.start_transitions(&one, &zero, &shown, 25.0, &mut changes);
		assert_eq!(
			motion.sample(&zero, 37.5, &mut changes).0.paint.opacity,
			0.125
		);
		let (shown, next) = motion.sample(&zero, 50.0, &mut changes);

		assert_eq!((shown.paint.opacity, next), (0.0, Next::Still));
		assert!(motion.active.is_none());
	}

	/// 透明度を 0 から 1 にするキーフレームを、`spec` の指定で始める。
	fn play(spec: AnimationSpec, now: Time, reduced: bool) -> (NodeMotion, Rc<Style>) {
		let mut motion = NodeMotion::default();

		motion.set_animations(
			&[spec],
			now,
			reduced,
			&mut Changes::default(),
			|_, needed| {
				let mut tracks = Tracks::default();
				let mut frame = Style::default();

				for at in [0.0, 1.0] {
					if needed {
						frame.paint.opacity = at;
						tracks.record(at, &frame, |name| name == "opacity");
					}
				}

				Some(tracks)
			},
		);
		(motion, Rc::new(Style::default()))
	}

	/// 1 秒の動きの指定を作る。
	fn spec(delay: f32, iterations: f32) -> AnimationSpec {
		AnimationSpec {
			name: "fade".into(),
			timing: Timing {
				duration: 1000.0,
				delay,
				easing: Easing::Linear,
			},
			iterations,
			reverse: false,
			alternate: false,
			fill_backwards: false,
			fill_forwards: false,
			paused: false,
		}
	}

	/// 待ち時間は始まる時刻だけを知らせ、起動から 30 日後に始めても位置の誤差を増やさない。
	#[test]
	fn delayed_animations_wake_once_and_stay_precise() {
		let start = 30.0 * 24.0 * 3_600_000.0 + 0.3;
		let (mut motion, base) = play(spec(70.0, f32::INFINITY), start, false);
		let mut changes = Changes::default();
		let (shown, next) = motion.sample(&base, start, &mut changes);

		assert!(Rc::ptr_eq(&shown, &base));
		assert_eq!(next, Next::At(start + 70.0));
		let (shown, next) = motion.sample(&base, start + 70.0, &mut changes);

		assert_eq!((shown.paint.opacity, next), (0.0, Next::Frame));
		let later = start + 70.0 + 40.0 * 24.0 * 3_600_000.0 + 250.0;
		let (shown, _) = motion.sample(&base, later, &mut changes);

		assert!((shown.paint.opacity - 0.25).abs() < 0.000_1);
	}

	/// 軽減時は `fill` の規則どおりに終わり、終わりのないものは始まりの状態で待つ。
	#[test]
	fn reduced_animations_settle_immediately() {
		let mut changes = Changes::default();
		let kept = AnimationSpec {
			fill_forwards: true,
			..spec(500.0, 3.0)
		};
		let (mut motion, base) = play(kept, 100.0, true);
		let (shown, next) = motion.sample(&base, 100.0, &mut changes);

		assert_eq!((shown.paint.opacity, next), (1.0, Next::Still));
		let (mut motion, base) = play(spec(500.0, 3.0), 100.0, true);
		let (shown, next) = motion.sample(&base, 100.0, &mut changes);

		assert!(Rc::ptr_eq(&shown, &base) && next == Next::Still);
		let (mut motion, base) = play(spec(500.0, f32::INFINITY), 100.0, true);

		for now in [100.0, 9000.0] {
			let (shown, next) = motion.sample(&base, now, &mut changes);

			assert_eq!((shown.paint.opacity, next), (0.0, Next::Still));
		}
	}

	/// `ease-in-out` の中央が半分になることと、段階的な進み方を確認する。
	#[test]
	fn easing_curves() {
		let middle = ease(Easing::Bezier(0.42, 0.0, 0.58, 1.0), 0.5);

		assert!((middle - 0.5).abs() < 0.001);
		assert_eq!(ease(Easing::Steps(4, Jump::End), 0.6), 0.5);
		assert_eq!(ease(Easing::Steps(4, Jump::Start), 0.6), 0.75);
		assert_eq!(ease(Easing::Steps(3, Jump::None), 0.4), 0.5);
		assert_eq!(ease(Easing::Steps(3, Jump::None), 0.9), 1.0);
		assert_eq!(ease(Easing::Steps(3, Jump::Both), 0.0), 0.25);
		assert_eq!(ease(Easing::Steps(3, Jump::Both), 1.0), 1.0);
	}
}
