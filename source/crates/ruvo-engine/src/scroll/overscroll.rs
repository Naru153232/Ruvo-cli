//! 端より先へ引いたときの表示。指に付いて少しだけ動き、離すと戻る。
//!
//! アプリに伝えるスクロールの位置は、引いている間も範囲の中に保つ。

use ruvo_platform::{JsEngine, NodeId, OverscrollStyle, Platform, Point, TextSystem, Time};
use serde_json::json;

use super::{length, options, zip};
use crate::containing::scrollers;
use crate::css::style::Overflow;
use crate::engine::Engine;

/// 引いた距離に対して、表示が動き始めるときの割合。
const STIFFNESS: f32 = 0.55;
/// 表示をずらせる最大の割合。枠の長さに対する値。
const LIMIT: f32 = 0.9;
/// 戻る速さ(1ミリ秒あたり)。行き過ぎずに一番早く戻る動きにする。
const RETURN: f32 = 0.012;
/// 戻り終えたとみなす距離。
const NEAR: f32 = 0.5;
/// 跳ね返りに使う勢いの上限(1ミリ秒あたりのピクセル数)。
const MAX_SPEED: f32 = 6.0;
/// 上端より先へ、この距離を超えて引いて離すと、更新の依頼を伝える。
const REFRESH: f32 = 48.0;

/// 端より先へ引いている要素。
pub(super) struct Pull {
	target: NodeId,
	/// 表示のずれ。正の値は右端と下端より先を表す。
	by: Point,
	velocity: Point,
	time: Time,
	/// 指で引いているか。離すと戻り始める。
	held: bool,
}

impl Pull {
	/// 引いている要素を返す。
	pub(super) fn target(&self) -> NodeId {
		self.target
	}

	/// 表示のずれを返す。
	pub(super) fn by(&self) -> Point {
		self.by
	}

	/// 戻っている途中かを返す。
	pub(super) fn is_returning(&self) -> bool {
		!self.held
	}
}

/// 引いた距離を、表示のずれにする。引くほど動きにくくなる。
fn resist(distance: f32, size: f32) -> f32 {
	if size <= 0.0 {
		return 0.0;
	}

	let by = size * (1.0 - 1.0 / (distance.abs() * STIFFNESS / size + 1.0));

	by.min(size * LIMIT).copysign(distance)
}

/// 表示のずれから、引いた距離を求める。
fn distance(by: f32, size: f32) -> f32 {
	if size <= 0.0 {
		return 0.0;
	}

	let shown = by.abs().min(size * LIMIT);

	(shown * size / ((size - shown) * STIFFNESS)).copysign(by)
}

/// 引いた分を、内側への移動で戻す。戻した後のずれと、使わなかった移動量を返す。
fn relax(by: f32, delta: f32, size: f32) -> (f32, f32) {
	if by * delta >= 0.0 {
		return (by, delta);
	}

	let old = distance(by, size);
	let new = old + delta;

	match old * new > 0.0 {
		true => (resist(new, size), 0.0),
		false => (0.0, new),
	}
}

/// 時間が進んだ後の、ずれと速さを返す。反対側へは行き過ぎない。
fn spring(by: f32, velocity: f32, elapsed: f32) -> (f32, f32) {
	let decay = (-RETURN * elapsed).exp();
	let pace = velocity + RETURN * by;
	let new = (by + pace * elapsed) * decay;

	match by * new < 0.0 {
		true => (0.0, 0.0),
		false => (new, (velocity - RETURN * pace * elapsed) * decay),
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 端より先へ引ける要素と、その要素が受け取る移動量を返す。中身が収まる向きには引けない。
	pub(super) fn pull_target(&self, target: NodeId, rest: Point) -> Option<(NodeId, Point)> {
		let style = self.platform.scroll_style().overscroll;

		if style == OverscrollStyle::None || self.viewport.reduced_motion {
			return None;
		}

		self.scroll_chain(target, rest).into_iter().find_map(|id| {
			if !options::bounces(&self.tree, id) {
				return None;
			}

			let range = self.pull_range(id);
			let rest = zip(rest, range, |rest, range| match range > 0.0 {
				true => rest,
				false => 0.0,
			});

			(rest != Point::default()).then_some((id, rest))
		})
	}

	/// 引ける向きを、動かせる量で返す。収まる向きにも引く指定では、0 より大きくする。
	pub(super) fn pull_range(&self, id: NodeId) -> Point {
		let range = self.user_range(id).size();

		if !options::enabled(&self.tree, id) || !options::bounces(&self.tree, id) {
			return range;
		}

		let (across, down) = options::always_bounces(&self.tree, id);
		let style = &self.tree.nodes[&id].style.layout;
		let allow = |range: f32, always: bool, overflow: Overflow| match always {
			true if overflow == Overflow::Scroll => range.max(1.0),
			_ => range,
		};

		Point {
			x: allow(range.x, across, style.overflow_x),
			y: allow(range.y, down, style.overflow_y),
		}
	}

	/// 引いている要素の、枠の大きさを返す。`target` の祖先でなければ `None`。
	fn pulled_size(&self, target: NodeId) -> Option<Point> {
		let id = self.input.scrolling.pull.as_ref()?.target;
		let size = self.tree.get(id)?.layout.rect;
		let inside = scrollers(&self.tree, target).any(|ancestor| ancestor == id);

		inside.then_some(Point {
			x: size.width,
			y: size.height,
		})
	}

	/// 戻っている途中の要素を、指で押さえて止める。
	pub(crate) fn hold_pull(&mut self, target: NodeId) {
		if self.pulled_size(target).is_some()
			&& let Some(pull) = &mut self.input.scrolling.pull
		{
			(pull.held, pull.velocity) = (true, Point::default());
		}
	}

	/// 引いた分を先に戻し、残りの移動量を返す。
	pub(super) fn relax_pull(&mut self, target: NodeId, delta: Point) -> Point {
		let Some(size) = self.pulled_size(target) else {
			return delta;
		};
		let Some(pull) = &mut self.input.scrolling.pull else {
			return delta;
		};
		let (x, y) = (
			relax(pull.by.x, delta.x, size.x),
			relax(pull.by.y, delta.y, size.y),
		);

		// 内側へ動かしていなければ、戻っている途中の動きを止めない。
		if (Point { x: x.0, y: y.0 }) == pull.by {
			return delta;
		}

		(pull.held, pull.velocity) = (true, Point::default());
		self.show_pull(Point { x: x.0, y: y.0 });

		Point { x: x.1, y: y.1 }
	}

	/// 使わなかった移動量で、端より先へ引く。引けたかを返す。
	pub(super) fn pull(&mut self, target: NodeId, rest: Point) -> bool {
		let Some((id, rest)) = self.pull_target(target, rest) else {
			return false;
		};
		let by = self.start_pull(id);
		let size = self.tree.nodes[&id].layout.rect;
		let step = |by: f32, rest: f32, size: f32| match rest == 0.0 {
			true => by,
			false => resist(distance(by, size) + rest, size),
		};

		self.show_pull(Point {
			x: step(by.x, rest.x, size.width),
			y: step(by.y, rest.y, size.height),
		});
		true
	}

	/// 端に着いたときの勢いで跳ね返る。跳ね返る要素があったかを返す。
	pub(super) fn launch_pull(&mut self, target: NodeId, rest: Point, velocity: Point) -> bool {
		let Some((id, rest)) = self.pull_target(target, rest) else {
			return false;
		};

		self.start_pull(id);
		self.release_pull(zip(velocity, rest, |velocity, rest| match rest == 0.0 {
			true => 0.0,
			false => velocity,
		}));
		self.show_bar(id);
		true
	}

	/// 引く要素を決め、今のずれを返す。別の要素を引いていたら、そちらはすぐに元へ戻す。
	fn start_pull(&mut self, id: NodeId) -> Point {
		let same = (self.input.scrolling.pull.as_ref()).is_some_and(|pull| pull.target == id);

		if !same {
			self.show_pull(Point::default());
			self.input.scrolling.pull = Some(Pull {
				target: id,
				by: Point::default(),
				velocity: Point::default(),
				time: self.platform.now(),
				held: true,
			});
		}

		let pull = self.input.scrolling.pull.as_mut();

		pull.map_or(Point::default(), |pull| {
			pull.held = true;
			pull.by
		})
	}

	/// 指を離し、元の位置へ戻し始める。既に戻っている途中なら変えない。
	pub(crate) fn release_pull(&mut self, velocity: Point) {
		let now = self.platform.now();
		let mut refresh = None;

		if let Some(pull) = &mut self.input.scrolling.pull
			&& pull.held
		{
			// 負の値は上端より先を表す。
			refresh = (pull.by.y < -REFRESH).then_some(pull.target);
			let speed = |value: f32| value.clamp(-MAX_SPEED, MAX_SPEED);

			pull.held = false;
			pull.time = now;
			pull.velocity = Point {
				x: speed(velocity.x),
				y: speed(velocity.y),
			};
		}

		if let Some(target) = refresh {
			self.emit(target, "refresh", json!({}));
		}
	}

	/// 離した後の、元の位置へ戻る動きを進める。
	pub(super) fn return_pull(&mut self, now: Time) {
		let Some(pull) = &mut self.input.scrolling.pull else {
			return;
		};

		if pull.held {
			return;
		}

		let elapsed = (now - pull.time).max(0.0) as f32;
		let (x, y) = (
			spring(pull.by.x, pull.velocity.x, elapsed),
			spring(pull.by.y, pull.velocity.y, elapsed),
		);
		let (by, velocity) = (Point { x: x.0, y: y.0 }, Point { x: x.1, y: y.1 });
		// 端に着いた直後は、ずれがなくても勢いが残っている。
		let ends = length(by) < NEAR && length(velocity) < NEAR * RETURN;

		(pull.time, pull.velocity) = (now, velocity);
		self.show_pull(by);

		if ends {
			self.show_pull(Point::default());
			self.input.scrolling.pull = None;
		}
	}

	/// 表示のずれを、引いている要素に反映する。指で元の位置まで戻したら、引くのをやめる。
	fn show_pull(&mut self, by: Point) {
		let style = self.platform.scroll_style().overscroll;
		let Some(pull) = &mut self.input.scrolling.pull else {
			return;
		};
		let (id, ends) = (pull.target, pull.held && by == Point::default());

		pull.by = by;

		if ends {
			self.input.scrolling.pull = None;
		}

		let Some(node) = self.tree.get_mut(id) else {
			self.input.scrolling.pull = None;
			return;
		};
		let (shift, stretch) = match style {
			OverscrollStyle::Stretch => (Point::default(), by),
			_ => (by, Point::default()),
		};

		if (node.layout.shift, node.layout.stretch) != (shift, stretch) {
			(node.layout.shift, node.layout.stretch) = (shift, stretch);
			self.dirty = true;
			self.show_bar(id);
		}
	}
}
