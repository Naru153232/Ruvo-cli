//! 指を離した後の止まり方。慣性、決まった位置への吸着、途中で止めた動きの続き。
//!
//! ページのように決まった位置に止まる要素は、指を取られたか、動いている途中で触れられても、
//! 触れている指がなくなれば必ずその位置まで動かす。

use ruvo_platform::{JsEngine, NodeId, Platform, Point, TextSystem, Time};

use super::{
	Drag, FLING_DECAY, FLING_STOP, Fling, GLIDE_DECAY, GLIDE_STOP, Glide, length, options, zip,
};
use crate::containing::scrollers;
use crate::css::style::Overflow;
use crate::engine::Engine;
use crate::hit::{ScrollRange, scroll_range};
use crate::scroll::overscroll::Pull;
use crate::tree::Tree;

/// ページごとに止まる要素の、配置し直す前の枠の大きさ。
pub(crate) struct Paged {
	id: NodeId,
	view: Point,
}

/// 動かしてある、ページごとに止まる要素を集める。
pub(crate) fn paged(tree: &Tree) -> Vec<Paged> {
	let moved = (tree.nodes.iter()).filter(|(id, node)| {
		node.layout.scroll != Point::default() && options::is_paged(tree, **id)
	});

	moved
		.map(|(id, node)| Paged {
			id: *id,
			view: Point {
				x: node.layout.rect.width,
				y: node.layout.rect.height,
			},
		})
		.collect()
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 慣性と、決まった位置への移動をすべて止める。端より先に引いていれば、戻し始める。
	pub(crate) fn stop_scroll(&mut self) {
		self.stop_where(|_| true);
	}

	/// `target` の上での操作で動く要素だけを止める。離れた所の一覧は動き続ける。
	pub(crate) fn stop_scroll_over(&mut self, target: NodeId) {
		let over: Vec<NodeId> = scrollers(&self.tree, target).collect();

		self.stop_where(|id| over.contains(&id));
	}

	/// アプリが動かす1つの要素を止める。行き先はアプリが決めるので、後で吸着させない。
	pub(crate) fn stop_scroller(&mut self, target: NodeId) {
		self.stop_where(|id| id == target);
		self.input.scrolling.loose.retain(|id| *id != target);
	}

	/// 条件に合う要素の動きを止め、後で止まるべき位置まで動かせるように覚える。
	fn stop_where(&mut self, stops: impl Fn(NodeId) -> bool) {
		let mover = self.fling_mover();
		let scrolling = &mut self.input.scrolling;
		let fling =
			(scrolling.fling).take_if(|fling| stops(fling.target) || mover.is_some_and(&stops));
		let glides: Vec<Glide> = scrolling
			.glides
			.extract_if(.., |glide| stops(glide.target))
			.collect();

		(scrolling.loose).extend(glides.iter().map(|glide| glide.target));

		if let Some(fling) = fling {
			scrolling
				.loose
				.extend([Some(fling.target), mover].into_iter().flatten());
			self.release_pull(Point::default());
			self.emit_position(fling.target, "momentumscrollend");
		}

		for glide in glides.into_iter().filter(|glide| glide.thrown) {
			self.emit_position(glide.target, "momentumscrollend");
		}
	}

	/// 慣性で実際に動いている要素を返す。
	fn fling_mover(&self) -> Option<NodeId> {
		let fling = self.input.scrolling.fling.as_ref()?;

		// 内側が端に着いていれば、動いているのは余りを受け取る外側になる。
		let chain = self.scroll_chain(fling.target, fling.velocity);

		chain
			.into_iter()
			.find(|id| self.moves_by(*id, fling.velocity))
	}

	/// この向きに、範囲の中で動けるかを返す。
	fn moves_by(&self, id: NodeId, delta: Point) -> bool {
		let (new, _) = self.scroll_step(id, delta);

		new != self.tree.nodes[&id].layout.scroll
	}

	/// 指を離した後の動きが続いている要素と、端から戻っている途中の要素を返す。
	pub(crate) fn moving_scrollers(&self) -> Vec<NodeId> {
		let scrolling = &self.input.scrolling;
		let returning = (scrolling.pull.as_ref())
			.filter(|pull| pull.is_returning())
			.map(Pull::target);
		let glides = scrolling.glides.iter().filter(|glide| glide.thrown);

		(glides.map(|glide| glide.target))
			.chain(self.fling_mover())
			.chain(returning)
			.collect()
	}

	/// 吸着に使う範囲を返す。途中で `scrollEnabled` を外されても、ページの間には残さない。
	fn snap_range(&self, id: NodeId) -> ScrollRange {
		let mut range = scroll_range(&self.tree, id, &self.viewport);
		let style = &self.tree.nodes[&id].style.layout;

		if style.overflow_x != Overflow::Scroll {
			(range.min.x, range.max.x) = (0.0, 0.0);
		}

		if style.overflow_y != Overflow::Scroll {
			(range.min.y, range.max.y) = (0.0, 0.0);
		}

		range
	}

	/// 1つの向きの、`from` から `end` へ動くときの吸着先を返す。
	fn snap_along(
		&self,
		id: NodeId,
		horizontal: bool,
		(from, end): (f32, f32),
		single: bool,
	) -> Option<f32> {
		let range = self.snap_range(id);
		let rect = self.tree.nodes[&id].layout.rect;
		let axis = options::Axis {
			now: from,
			end,
			min: options::component(range.min, horizontal),
			max: options::component(range.max, horizontal),
			view: match horizontal {
				true => rect.width,
				false => rect.height,
			},
			single,
		};

		options::target(&self.tree, id, &axis)
	}

	/// 今の位置の、横か縦だけを置き換える。
	fn scrolled_to(&self, id: NodeId, horizontal: bool, to: f32) -> Point {
		let now = self.tree.nodes[&id].layout.scroll;

		match horizontal {
			true => Point { x: to, ..now },
			false => Point { y: to, ..now },
		}
	}

	/// 指を離したときの吸着先を返す。指定がなければ `None`。
	fn snap_to(&self, id: NodeId, velocity: Point) -> Option<Point> {
		let node = self.tree.get(id)?;
		let size = self.snap_range(id).size();
		// 縦横の両方に動く枠では、払った向きに合わせる。止めて離したら、枠の並びの向き。
		let sideways = match velocity == Point::default() {
			true => node
				.element()
				.is_some_and(|element| element.classes.iter().any(|c| &**c == "ruvo-horizontal")),
			false => velocity.x.abs() > velocity.y.abs(),
		};
		let horizontal = size.x > 0.0 && (sideways || size.y <= 0.0);
		let now = options::component(node.layout.scroll, horizontal);
		let speed = options::component(velocity, horizontal);
		// ほとんど止まっている指は、勢いを付けない。
		let end = match speed.abs() > FLING_STOP {
			true => now + speed * options::decay(&self.tree, id, FLING_DECAY),
			false => now,
		};
		let to = self.snap_along(id, horizontal, (now, end), false)?;

		Some(self.scrolled_to(id, horizontal, to))
	}

	/// キーで `from` から `to` へ動かすときの吸着先を返す。必ず押した向きに進む。
	pub(super) fn snap_step(
		&self,
		id: NodeId,
		from: Point,
		to: Point,
		direction: Point,
	) -> Option<Point> {
		let horizontal = direction.x != 0.0;
		let pick = |point| options::component(point, horizontal);
		let (from, end) = (pick(from), pick(to));
		let near = self.snap_along(id, horizontal, (from, end), false)?;
		let advances = (near - from) * pick(direction) > GLIDE_STOP;
		let to = match advances {
			true => near,
			false => self.snap_along(id, horizontal, (from, end), true)?,
		};

		Some(self.scrolled_to(id, horizontal, to))
	}

	/// 止まるべき位置からずれていれば、その位置を返す。動いている途中と、範囲の端は除く。
	fn misplaced(&self, id: NodeId) -> Option<Point> {
		let glides = &self.input.scrolling.glides;

		if glides.iter().any(|glide| glide.target == id) {
			return None;
		}

		let to = self.snap_to(id, Point::default())?;
		let now = self.tree.get(id)?.layout.scroll;
		let ScrollRange { min, max } = self.snap_range(id);
		let differs = |to: f32, now: f32, min: f32, max: f32| {
			(to - now).abs() > GLIDE_STOP && now > min && now < max
		};

		(differs(to.x, now.x, min.x, max.x) || differs(to.y, now.y, min.y, max.y)).then_some(to)
	}

	/// `target` の上での操作で動く要素のうち、位置のずれたものを直す。
	pub(super) fn settle_over(&mut self, target: NodeId) {
		for id in scrollers(&self.tree, target).collect::<Vec<_>>() {
			if let Some(to) = self.misplaced(id) {
				self.start_snap(id, to);
			}
		}
	}

	/// 触れている指がなくなったら、途中で止めた要素を止まるべき位置まで動かす。
	pub(crate) fn settle_loose(&mut self) {
		if self.input.is_pressed() {
			return;
		}

		for id in std::mem::take(&mut self.input.scrolling.loose) {
			if let Some(to) = self.misplaced(id) {
				self.start_snap(id, to);
			}
		}
	}

	/// 拡大などに取られたドラッグを、後で位置を直すものとして覚える。
	pub(crate) fn loosen(&mut self, target: NodeId) {
		let over: Vec<NodeId> = scrollers(&self.tree, target).collect();

		self.input.scrolling.loose.extend(over);
	}

	/// ドラッグが始まったので、この上の要素の位置は離したときに決める。
	pub(crate) fn take_over(&mut self, target: NodeId) {
		let over: Vec<NodeId> = scrollers(&self.tree, target).collect();

		(self.input.scrolling.loose).retain(|id| !over.contains(id));
	}

	/// 決まった位置に止まる要素の、今の位置を返す。
	pub(super) fn snap_positions(&self, target: NodeId) -> Vec<(NodeId, Point)> {
		scrollers(&self.tree, target)
			.filter(|id| options::snap(&self.tree, *id).is_some())
			.map(|id| (id, self.tree.nodes[&id].layout.scroll))
			.collect()
	}

	/// トラックパッドで動いた要素を覚える。
	pub(super) fn note_moved(&mut self, before: Vec<(NodeId, Point)>) {
		for (id, old) in before {
			let moved = (self.tree.get(id)).is_some_and(|node| node.layout.scroll != old);
			let known = &mut self.input.scrolling.trackpad.moved;

			if moved && !known.contains(&id) {
				known.push(id);
			}
		}
	}

	/// トラックパッドで動かした要素が、もう止まるべき位置にあれば、止まったことを伝える。
	/// ずれていれば、その位置まで動いた後に伝わる。
	pub(super) fn finish_moved(&mut self, moved: Vec<NodeId>) {
		for id in moved {
			let glides = &self.input.scrolling.glides;

			if glides.iter().any(|glide| glide.target == id) {
				continue;
			}

			match self.misplaced(id) {
				Some(to) => self.start_snap(id, to),
				None => self.emit_position(id, "momentumscrollend"),
			}
		}
	}

	/// 指を離した後の動きとして、`to` まで動かす。始まりと終わりをアプリに伝える。
	pub(super) fn start_snap(&mut self, id: NodeId, to: Point) {
		let Some(node) = self.tree.get(id) else {
			return;
		};
		let by = zip(to, node.layout.scroll, |to, now| to - now);

		if length(by) < GLIDE_STOP {
			self.scroll_node(id, by);
			return;
		}

		self.emit_position(id, "momentumscrollbegin");
		self.start_glide_to(id, to, true);
	}

	/// `to` までの移動を始める。動きを減らす設定では、すぐに移る。
	pub(crate) fn glide_to(&mut self, id: NodeId, to: Point) {
		self.start_glide_to(id, to, false);
	}

	/// 移動を始める。同じ要素の前の移動は置き換える。
	fn start_glide_to(&mut self, id: NodeId, to: Point, thrown: bool) {
		// 始まりの通知で、アプリが要素を消すことがある。
		let Some(node) = self.tree.get(id) else {
			return;
		};
		let now = node.layout.scroll;

		self.input
			.scrolling
			.glides
			.retain(|glide| glide.target != id);

		if self.viewport.reduced_motion {
			self.scroll_node(id, zip(to, now, |to, now| to - now));

			if thrown {
				self.emit_position(id, "momentumscrollend");
			}

			return;
		}

		self.input.scrolling.glides.push(Glide {
			target: id,
			to,
			time: self.platform.now(),
			thrown,
		});
		self.dirty = true;
	}

	/// ドラッグの終わりを伝え、離した後の動きを始める。
	///
	/// 同じ要素をほかの指も動かしていれば、最後の指が離れるまで続いているとみなす。
	pub(crate) fn end_drag(&mut self, drag: Drag, velocity: Point) {
		if self.dragging_fingers(drag.target) > 0 {
			return;
		}

		self.emit_position(drag.target, "scrollenddrag");
		self.throw_scroll(drag.target, velocity);
	}

	/// 指を離した後の動きを始める。
	pub(crate) fn throw_scroll(&mut self, target: NodeId, velocity: Point) {
		let by = self
			.input
			.scrolling
			.pull
			.as_ref()
			.map_or(Point::default(), Pull::by);
		let outward = by.x * velocity.x + by.y * velocity.y >= 0.0;

		// 端より先に引いたまま離したら、内側へ払ったときだけ慣性を続ける。
		if by != Point::default() && outward {
			self.release_pull(velocity);
			self.settle_over(target);
			return;
		}

		let fast = length(velocity) > FLING_STOP;
		let chain = self.scroll_chain(target, velocity);
		// 離した後に動く要素。勢いがないか、どれも端に着いていれば、一番内側の動ける要素にする。
		let lead = (chain.iter().copied())
			.find(|id| fast && self.moves_by(*id, velocity))
			.or_else(|| {
				(chain.iter().copied()).find(|id| self.user_range(*id).size() != Point::default())
			});
		let snapped = lead.and_then(|id| Some((id, self.snap_to(id, velocity)?)));

		if let Some((id, to)) = snapped {
			self.release_pull(Point::default());
			self.start_snap(id, to);
		}

		// 内側の余りで動いた外側のページも、途中に残さない。
		self.settle_over(target);

		if snapped.is_some() {
			return;
		}

		if !fast {
			self.release_pull(Point::default());
			return;
		}

		self.input.scrolling.fling = Some(Fling {
			target,
			velocity,
			time: self.platform.now(),
			decay: options::decay(&self.tree, target, FLING_DECAY),
		});
		self.emit_position(target, "momentumscrollbegin");
	}

	/// 指を離した後のスクロールを進める。
	pub(super) fn fling(&mut self, now: Time) {
		let Some(mut fling) = self.input.scrolling.fling.take() else {
			return;
		};

		if self.tree.get(fling.target).is_none() {
			self.release_pull(Point::default());
			return;
		}

		let elapsed = (now - fling.time) as f32;
		let decay = (-elapsed / fling.decay).exp();
		let distance = fling.decay * (1.0 - decay);
		let delta = Point {
			x: fling.velocity.x * distance,
			y: fling.velocity.y * distance,
		};
		let left = self.relax_pull(fling.target, delta);
		let rest = self.scroll(fling.target, left);
		let moved = left != delta || rest != left;

		// 端に着いた向きは、残りの勢いで跳ね返る。
		if self.launch_pull(fling.target, rest, fling.velocity) {
			fling.velocity = zip(fling.velocity, rest, |velocity, rest| match rest == 0.0 {
				true => velocity,
				false => 0.0,
			});
		}

		fling.velocity.x *= decay;
		fling.velocity.y *= decay;
		fling.time = now;

		// 時間が進んでいなければ、動かなくても続ける。
		if length(fling.velocity) > FLING_STOP && (moved || elapsed <= 0.0) {
			self.input.scrolling.fling = Some(fling);
		} else {
			self.release_pull(Point::default());
			self.settle_over(fling.target);
			self.emit_position(fling.target, "momentumscrollend");
		}
	}

	/// 決まった位置へ近づける。
	pub(super) fn glide(&mut self, now: Time) {
		for mut glide in std::mem::take(&mut self.input.scrolling.glides) {
			if self.advance_glide(&glide, now) {
				glide.time = now;
				self.input.scrolling.glides.push(glide);
			} else if glide.thrown {
				self.emit_position(glide.target, "momentumscrollend");
			}
		}
	}

	/// 1つの要素を進め、まだ続くかを返す。
	fn advance_glide(&mut self, glide: &Glide, now: Time) -> bool {
		let Some(node) = self.tree.get(glide.target) else {
			return false;
		};
		let elapsed = (now - glide.time) as f32;
		let old = node.layout.scroll;
		let left = zip(glide.to, old, |to, old| to - old);

		if length(left) < GLIDE_STOP {
			self.scroll_node(glide.target, left);
			return false;
		}

		let part = 1.0 - (-elapsed / GLIDE_DECAY).exp();

		self.scroll_node(
			glide.target,
			Point {
				x: left.x * part,
				y: left.y * part,
			},
		);
		let node = self.tree.get(glide.target);
		let moved = node.is_some_and(|node| node.layout.scroll != old);

		// 中身が縮んで目的の位置へ進めなくなったら終える。
		moved || elapsed <= 0.0
	}

	/// 画面の回転などで枠の大きさが変わったページを、同じページの新しい位置へ動かす。
	/// 位置を変えた要素を返す。
	pub(crate) fn keep_pages(&mut self, before: Vec<Paged>) -> Vec<NodeId> {
		let mut moved = Vec::new();

		for Paged { id, view } in before {
			let Some(node) = self.tree.get_mut(id) else {
				continue;
			};
			let ratio = |old: f32, new: f32| match old > 0.0 && new > 0.0 {
				true => new / old,
				false => 1.0,
			};
			let rect = node.layout.rect;
			let ratio = Point {
				x: ratio(view.x, rect.width),
				y: ratio(view.y, rect.height),
			};
			let scale = |point: Point| zip(point, ratio, |value, ratio| value * ratio);
			let scroll = scale(node.layout.scroll);

			if scroll == node.layout.scroll {
				continue;
			}

			node.layout.scroll = scroll;
			moved.push(id);

			for glide in &mut self.input.scrolling.glides {
				if glide.target == id {
					glide.to = scale(glide.to);
				}
			}
		}

		moved
	}
}
