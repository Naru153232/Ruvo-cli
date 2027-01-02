//! スクロールの位置の計算。指、ホイール、トラックパッド、キーのどれで動かしても同じ規則を使う。
//!
//! - 内側の要素から順に動かし、余りを外側に渡す
//! - 指を離した後の慣性と、キーで動かすときの滑らかな移動
//! - 縦か横だけに動かす固定

mod bars;
mod native;
mod options;
mod overscroll;
mod settle;

use ruvo_platform::{
	JsEngine, KeyEvent, NodeId, Platform, Point, TextSystem, Time, WheelEvent, WheelPhase,
};
use serde_json::json;

use crate::containing::scrollers;
use crate::css::style::{Overflow, Overscroll};
use crate::engine::Engine;
use crate::hit::{ScrollRange, hit, scroll_range};

pub use bars::Bar;
pub(crate) use native::MAX_CONTENT_PIXELS;
pub use native::NativePage;
pub(crate) use options::{dismisses_keyboard, persistent_bar};
use overscroll::Pull;
pub(crate) use settle::paged;

/// 指を離した後のスクロールが弱まる速さ。
const FLING_DECAY: f32 = 325.0;
/// これより遅くなったら止める速さ(1ミリ秒あたりのピクセル数)。
const FLING_STOP: f32 = 0.02;
/// 一方の動きがもう一方のこの倍数を超えたら、その向きだけに動かす。
const LOCK_RATIO: f32 = 1.7;
/// トラックパッドの向きを決めるまでの移動量。
const LOCK_TRAVEL: f32 = 4.0;
/// 矢印キーで動かす量。
const LINE: f32 = 40.0;
/// PageUp、PageDown、空白キーで動かす量。見えている長さに対する割合。
const PAGE: f32 = 0.9;
/// キーで動かすときに、残りの距離が縮まる速さ。
const GLIDE_DECAY: f32 = 60.0;
/// トラックパッドから指を離した後、OS の慣性が届くのを待つミリ秒数。
const MOMENTUM_WAIT: Time = 100.0;
/// 目的の位置に着いたとみなす距離。
const GLIDE_STOP: f32 = 0.5;

/// 動いている途中のスクロール。
#[derive(Default)]
pub struct Scrolling {
	fling: Option<Fling>,
	/// 決まった位置への移動。要素ごとに1つ。
	glides: Vec<Glide>,
	/// 触れて止めたか、指を取られて、止まるべき位置からずれているかもしれない要素。
	loose: Vec<NodeId>,
	pull: Option<Pull>,
	pub(super) bars: Vec<Bar>,
	trackpad: Trackpad,
	/// 中身が縮んで位置を戻したが、まだアプリに伝えていない要素。
	clamped: Vec<NodeId>,
	/// `onContentSizeChange` のある要素と、最後に伝えた中身の大きさ。
	watched: Vec<(NodeId, Option<Point>)>,
}

/// 指を離した後に続くスクロール。
struct Fling {
	target: NodeId,
	velocity: Point,
	time: Time,
	/// 弱まる時間の定数。
	decay: f32,
}

/// 決まった位置への移動。
struct Glide {
	target: NodeId,
	to: Point,
	time: Time,
	/// 指を離した後の動きの代わりか。慣性と同じく、始まりと終わりをアプリに伝える。
	thrown: bool,
}

/// トラックパッドに置いた指の状態。
#[derive(Default)]
struct Trackpad {
	stage: Stage,
	/// 指を置いてからの移動量。
	travel: Point,
	/// 最後に動いた時刻。
	time: Time,
	/// 指を離したまま慣性が届いていなければ、操作を終えたとみなす時刻。
	idle_at: Option<Time>,
	/// 最後に指の下にあった要素。指を離し終えたときの吸着に使う。
	target: Option<NodeId>,
	/// 動かした要素のうち、決まった位置に止まるもの。
	moved: Vec<NodeId>,
}

/// トラックパッドのスクロールの段階。
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
	/// 段階の分からない装置か、操作をしていない。
	#[default]
	Idle,
	/// 指が触れている。
	Held,
	/// 指を離した後の、OS による慣性。
	Momentum,
	/// 端で跳ね返った後。残りの慣性では、もう跳ね返らない。
	Spent,
}

/// 指によるスクロール。
#[derive(Clone, Copy)]
pub struct Drag {
	/// 動かす一番内側の要素。余りは、その祖先に渡す。
	pub target: NodeId,
	pub axis: Axis,
}

/// 動かす向き。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Axis {
	Horizontal,
	Vertical,
	Both,
}

impl Axis {
	/// 移動量の大きいほうの向きを返す。
	fn dominant(delta: Point) -> Self {
		match delta.x.abs() > delta.y.abs() {
			true => Self::Horizontal,
			false => Self::Vertical,
		}
	}

	/// この向きの成分だけを残す。
	pub fn mask(self, delta: Point) -> Point {
		match self {
			Self::Horizontal => Point { y: 0.0, ..delta },
			Self::Vertical => Point { x: 0.0, ..delta },
			Self::Both => delta,
		}
	}
}

/// キー1回で動かす量の単位。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
	Line,
	Page,
	End,
}

/// キーの表す単位と向きを返す。スクロールに使わないキーなら `None`。
fn key_motion(event: &KeyEvent) -> Option<(Unit, Point)> {
	let (unit, x, y) = match &*event.key {
		"ArrowLeft" => (Unit::Line, -1.0, 0.0),
		"ArrowRight" => (Unit::Line, 1.0, 0.0),
		"ArrowUp" => (Unit::Line, 0.0, -1.0),
		"ArrowDown" => (Unit::Line, 0.0, 1.0),
		"PageUp" => (Unit::Page, 0.0, -1.0),
		"PageDown" => (Unit::Page, 0.0, 1.0),
		" " if event.modifiers.shift => (Unit::Page, 0.0, -1.0),
		" " => (Unit::Page, 0.0, 1.0),
		"Home" => (Unit::End, 0.0, -1.0),
		"End" => (Unit::End, 0.0, 1.0),
		_ => return None,
	};

	Some((unit, Point { x, y }))
}

/// 2つの点の、同じ成分どうしを計算する。
fn zip(a: Point, b: Point, f: impl Fn(f32, f32) -> f32) -> Point {
	Point {
		x: f(a.x, b.x),
		y: f(a.y, b.y),
	}
}

/// 原点からの距離を返す。
fn length(point: Point) -> f32 {
	point.x.hypot(point.y)
}

impl Scrolling {
	/// 続けて描く必要があるかを返す。
	pub fn is_moving(&self) -> bool {
		self.fling.is_some()
			|| !self.glides.is_empty()
			|| self.pull.as_ref().is_some_and(Pull::is_returning)
			|| self.bars.iter().any(Bar::is_fading)
			|| !self.clamped.is_empty()
	}

	/// 次に処理が必要な時刻を返す。
	pub fn next_wake(&self) -> Option<Time> {
		let bars = self.bars.iter().filter_map(Bar::fade_time);

		bars.chain(self.trackpad.idle_at).reduce(f64::min)
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 今のスクロール位置を添えて、アプリに伝える。
	pub(crate) fn emit_position(&mut self, id: NodeId, kind: &str) {
		let Some(node) = self.tree.get(id) else {
			return;
		};
		let scroll = node.layout.scroll;

		self.emit(id, kind, json!({ "left": scroll.x, "top": scroll.y }));
	}

	/// 中身の大きさを知らせる要素を登録するか、外す。
	pub(crate) fn watch_content(&mut self, id: NodeId, watch: bool) {
		let watched = &mut self.input.scrolling.watched;

		watched.retain(|(target, _)| *target != id);

		if watch {
			watched.push((id, None));
		}
	}

	/// 中身の大きさが変わった要素を、アプリに伝える。
	pub(crate) fn report_content_sizes(&mut self) {
		if self.input.scrolling.watched.is_empty() {
			return;
		}

		let mut watched = std::mem::take(&mut self.input.scrolling.watched);
		let mut changed = Vec::new();

		watched.retain_mut(|(id, last)| {
			let Some(node) = self.tree.get(*id) else {
				return false;
			};
			let range = scroll_range(&self.tree, *id, &self.viewport).size();
			// 収まっている向きは、枠ではなく中身の大きさを伝える。
			let (flow, [top, right, bottom, left]) = (node.layout.flow, node.layout.padding);
			let along = |range: f32, view: f32, content: f32| match range > 0.0 {
				true => view + range,
				false => content,
			};
			let size = Point {
				x: along(
					range.x,
					node.layout.rect.width,
					flow.right - flow.left + left + right,
				),
				y: along(
					range.y,
					node.layout.rect.height,
					flow.bottom - flow.top + top + bottom,
				),
			};

			if *last != Some(size) {
				*last = Some(size);
				changed.push((*id, size));
			}

			true
		});
		self.input.scrolling.watched = watched;

		for (id, size) in changed {
			self.emit(
				id,
				"contentsizechange",
				json!({ "width": size.x, "height": size.y }),
			);
		}
	}

	/// 時刻に合わせてスクロールを進める。
	pub(crate) fn advance_scroll(&mut self, now: Time) {
		self.fling(now);
		self.glide(now);
		self.return_pull(now);
		self.fade_bars(now);
	}

	/// 指の移動でスクロールする。端まで動いたら、対応する環境ではその先へ引く。
	pub(crate) fn drag_scroll(&mut self, target: NodeId, delta: Point) {
		let left = self.relax_pull(target, delta);
		let rest = self.scroll(target, left);

		self.pull(target, rest);
	}

	/// `overscroll-behavior` の指定で、この向きの余りを外側に渡さない要素か。
	fn contains_scroll(&self, id: NodeId, delta: Point) -> bool {
		let style = &self.tree.nodes[&id].style.layout;

		match delta.x.abs() > delta.y.abs() {
			true => style.overscroll_x != Overscroll::Auto && self.user_range(id).size().x > 0.0,
			false => style.overscroll_y != Overscroll::Auto && self.user_range(id).size().y > 0.0,
		}
	}

	/// `delta` の動きが届く要素を、内側から順に返す。余りを渡さない要素で打ち切る。
	pub(crate) fn scroll_chain(&self, target: NodeId, delta: Point) -> Vec<NodeId> {
		let mut chain = Vec::new();

		for id in scrollers(&self.tree, target) {
			chain.push(id);

			if self.contains_scroll(id, delta) {
				break;
			}
		}

		chain
	}

	/// `travel` の向きの指を、余りを渡さない要素が受け持つか。受け持つ指は、外側の引く操作に渡さない。
	pub(crate) fn holds_scroll(&self, target: NodeId, travel: Point) -> bool {
		scrollers(&self.tree, target).any(|id| self.contains_scroll(id, travel))
	}

	/// [`Engine::holds_scroll`] を画面の位置で調べる。OS のシートを持つホストが使う。
	pub fn holds_scroll_at(&self, point: Point, travel: Point) -> bool {
		hit(&self.tree, point).is_some_and(|target| self.holds_scroll(target, travel))
	}

	/// 画面の位置を含むスクロールする要素のどれかが、先頭から離れているか。OS のシートを持つホストが使う。
	///
	/// 内側の一覧も調べる。指の下にない要素のスクロールは数えない。
	pub fn scrolled_at(&self, point: Point) -> bool {
		hit(&self.tree, point).is_some_and(|target| {
			scrollers(&self.tree, target).any(|id| self.tree.nodes[&id].layout.scroll.y > 0.5)
		})
	}

	/// ドラッグで動かす要素と向きを返す。動かせるものがなければ `None`。
	///
	/// 押した要素ではなく、スクロールする要素を返す。長い一覧では、動かしている間に押した行が消える。
	pub(crate) fn scroll_start(&self, target: NodeId, travel: Point) -> Option<Drag> {
		let axis = self.locked_axis(target, travel);

		if !self.can_scroll(target, axis.mask(travel)) {
			return None;
		}

		// 縦の一覧の上で横に動かしたときのように、この向きに動かない内側の要素は選ばない。
		let is_scrollable = |id: &NodeId| axis.mask(self.pull_range(*id)) != Point::default();
		let chain = self.scroll_chain(target, axis.mask(travel));
		let target = chain.into_iter().find(is_scrollable)?;

		// ホストに任せた要素は、指ではホストが動かす。
		if Some(target) == self.native {
			return None;
		}

		Some(Drag { target, axis })
	}

	/// 固定する向きを返す。縦横に動く要素を斜めに動かしたときだけ固定しない。
	fn locked_axis(&self, target: NodeId, travel: Point) -> Axis {
		let (x, y) = (travel.x.abs(), travel.y.abs());
		let diagonal = x < y * LOCK_RATIO && y < x * LOCK_RATIO;
		let mut ranges = scrollers(&self.tree, target).map(|id| self.user_range(id).size());
		let inner = ranges.find(|range| *range != Point::default());

		match inner {
			Some(range) if diagonal && range.x > 0.0 && range.y > 0.0 => Axis::Both,
			_ => Axis::dominant(travel),
		}
	}

	/// この向きに動かせる祖先があるかを返す。端より先へ引ける場合も含む。
	fn can_scroll(&self, target: NodeId, delta: Point) -> bool {
		let moves = self.scroll_chain(target, delta).into_iter().any(|id| {
			let (new, _) = self.scroll_step(id, delta);

			new != self.tree.nodes[&id].layout.scroll
		});

		moves || self.pull_target(target, delta).is_some()
	}

	/// 操作で動かせる範囲を返す。`overflow: hidden` の要素は操作では動かない。
	fn user_range(&self, id: NodeId) -> ScrollRange {
		let mut range = scroll_range(&self.tree, id, &self.viewport);
		let style = &self.tree.nodes[&id].style.layout;

		if !options::enabled(&self.tree, id) {
			return ScrollRange {
				min: Point::default(),
				max: Point::default(),
			};
		}

		if style.overflow_x != Overflow::Scroll {
			(range.min.x, range.max.x) = (0.0, 0.0);
		}

		if style.overflow_y != Overflow::Scroll {
			(range.min.y, range.max.y) = (0.0, 0.0);
		}

		range
	}

	/// スクロールした後の位置と、使わなかった移動量を返す。
	pub(crate) fn scroll_step(&self, id: NodeId, delta: Point) -> (Point, Point) {
		let ScrollRange { min, max } = self.user_range(id);
		let now = self.tree.nodes[&id].layout.scroll;
		let step = |now: f32, delta: f32, min: f32, max: f32| {
			if max <= min {
				return (now, delta);
			}

			let wanted = now + delta;
			let new = wanted.clamp(min, max);

			// 端に着いていなければ、足し算の丸めの誤差を余りにしない。
			match new == wanted {
				true => (new, 0.0),
				false => (new, wanted - new),
			}
		};
		let x = step(now.x, delta.x, min.x, max.x);
		let y = step(now.y, delta.y, min.y, max.y);

		(Point { x: x.0, y: y.0 }, Point { x: x.1, y: y.1 })
	}

	/// 内側の要素から順にスクロールし、余りを外側に渡す。最後まで使わなかった量を返す。
	fn scroll(&mut self, target: NodeId, mut delta: Point) -> Point {
		for id in self.scroll_chain(target, delta) {
			// `scroll` の通知を受けたアプリが、この祖先を消すことがある。
			let Some(node) = self.tree.get(id) else {
				break;
			};
			let old = node.layout.scroll;
			let (new, rest) = self.scroll_step(id, delta);

			delta = rest;

			if new != old {
				self.set_scroll(id, new);
			}
		}

		delta
	}

	/// 1つの要素だけを、範囲の中でスクロールする。
	pub(crate) fn scroll_node(&mut self, id: NodeId, by: Point) {
		let range = scroll_range(&self.tree, id, &self.viewport);
		let old = self.tree.nodes[&id].layout.scroll;
		let new = range.clamp(zip(old, by, |old, by| old + by));

		if new != old {
			self.set_scroll(id, new);
		}
	}

	/// スクロールの位置を変え、アプリに伝える。
	fn set_scroll(&mut self, id: NodeId, scroll: Point) {
		// 描いた画素を使い回せるときは、全体を描き直す印を付けない。
		let layered = self.moves_layer(id);

		if let Some(node) = self.tree.get_mut(id) {
			self.scrolled |= !node.is_text_field();
			node.layout.scroll = scroll;
			self.dirty |= !layered;
			self.show_bar(id);
			self.emit(id, "scroll", json!({ "left": scroll.x, "top": scroll.y }));
		}
	}

	/// 中身が縮んだときに、行き過ぎたスクロールを戻す。
	pub(crate) fn clamp_scroll(&mut self) {
		let scrolled = self
			.tree
			.nodes
			.iter()
			.filter(|(_, node)| node.layout.scroll != Point::default());

		for id in scrolled.map(|(id, _)| *id).collect::<Vec<_>>() {
			let range = scroll_range(&self.tree, id, &self.viewport);
			let node = self.tree.nodes.get_mut(&id).expect("確認済み");
			let new = range.clamp(node.layout.scroll);

			if new != node.layout.scroll {
				node.layout.scroll = new;

				// 入力欄の中の位置は、編集に合わせてEngineが決めるので伝えない。
				if !node.is_text_field() {
					self.input.scrolling.clamped.push(id);
				}
			}
		}
	}

	/// 中身が縮んで戻した位置を、アプリに伝える。配置の途中で画面が変わらないよう、後で呼ぶ。
	pub(crate) fn report_clamped(&mut self) {
		for id in std::mem::take(&mut self.input.scrolling.clamped) {
			if let Some(node) = self.tree.get(id) {
				self.set_scroll(id, node.layout.scroll);
			}
		}
	}

	/// ホイールを処理し、何かがスクロールしたかを返す。
	pub(crate) fn wheel(&mut self, event: WheelEvent) -> bool {
		let now = self.platform.now();
		let point = Point {
			x: event.x,
			y: event.y,
		};
		let delta = Point {
			x: event.delta_x,
			y: event.delta_y,
		};

		if let Some(target) = hit(&self.tree, point) {
			self.stop_scroll_over(target);
		}

		// 止めた通知で、アプリが要素を消すことがある。
		let Some(target) = hit(&self.tree, point) else {
			return false;
		};
		let elapsed = (now - self.input.scrolling.trackpad.time).max(1.0) as f32;
		let stage = self.input.scrolling.trackpad.stage;

		self.input.scrolling.trackpad.time = now;
		self.input.scrolling.trackpad.idle_at = None;

		if stage == Stage::Idle {
			let moved = self.scroll(target, delta) != delta;

			self.settle_loose();
			return moved;
		}

		self.input.scrolling.trackpad.target = Some(target);

		let delta = self.lock_trackpad(target, delta);
		let left = match stage {
			Stage::Held => self.relax_pull(target, delta),
			_ => delta,
		};
		let before = self.snap_positions(target);
		let rest = self.scroll(target, left);
		let moved = left != delta || rest != left;

		self.note_moved(before);

		let velocity = Point {
			x: delta.x / elapsed,
			y: delta.y / elapsed,
		};

		match stage {
			Stage::Held => self.pull(target, rest) || moved,
			Stage::Momentum if self.launch_pull(target, rest, velocity) => {
				self.input.scrolling.trackpad.stage = Stage::Spent;
				true
			}
			_ => moved,
		}
	}

	/// トラックパッドの動きを、縦か横に固定する。
	fn lock_trackpad(&mut self, target: NodeId, delta: Point) -> Point {
		let trackpad = &mut self.input.scrolling.trackpad;

		// 慣性に移った後は、指で動かしていたときの向きを保つ。
		if trackpad.stage == Stage::Held && length(trackpad.travel) < LOCK_TRAVEL {
			trackpad.travel = zip(trackpad.travel, delta, |travel, delta| travel + delta);
		}

		let travel = trackpad.travel;

		self.locked_axis(target, travel).mask(delta)
	}

	/// トラックパッドに指を置いたか、離したかを反映する。
	pub(crate) fn wheel_phase(&mut self, phase: WheelPhase) {
		match phase {
			WheelPhase::Began => {
				self.stop_scroll();
				self.input.scrolling.trackpad = Trackpad {
					stage: Stage::Held,
					time: self.platform.now(),
					..Trackpad::default()
				};
			}
			WheelPhase::Released => {
				let pulled = self.input.scrolling.pull.is_some();

				// 引いたまま離したら戻すだけにし、続く慣性では跳ね返らない。
				self.input.scrolling.trackpad.stage = match pulled {
					true => Stage::Spent,
					false => Stage::Momentum,
				};
				self.input.scrolling.trackpad.idle_at = Some(self.platform.now() + MOMENTUM_WAIT);
				self.release_pull(Point::default());
			}
			WheelPhase::Ended => {
				let trackpad = std::mem::take(&mut self.input.scrolling.trackpad);

				self.release_pull(Point::default());

				if let Some(target) = trackpad.target {
					self.settle_over(target);
				}

				self.finish_moved(trackpad.moved);
				self.settle_loose();
			}
		}
	}

	/// 指を離した後に慣性が届かなければ、操作を終える。速さがないとき、OS は終わりを知らせない。
	pub(crate) fn wake_trackpad(&mut self, now: Time) {
		if (self.input.scrolling.trackpad.idle_at).is_some_and(|at| at <= now) {
			self.wheel_phase(WheelPhase::Ended);
		}
	}

	/// トラックパッドから指を離した後の慣性を始める。速さは1ミリ秒あたりのピクセル数で渡す。
	///
	/// OS が慣性の移動量を送らないホストが、`WheelPhase::Released` の代わりに呼ぶ。
	pub fn throw_wheel(&mut self, point: Point, velocity: Point) {
		let trackpad = std::mem::take(&mut self.input.scrolling.trackpad);

		match hit(&self.tree, point) {
			Some(target) => {
				let axis = self.locked_axis(target, trackpad.travel);

				self.throw_scroll(target, axis.mask(velocity));
			}
			None => self.release_pull(Point::default()),
		}

		self.finish_moved(trackpad.moved);
		self.settle_loose();
		self.settle();
	}

	/// 矢印、PageUp、PageDown、空白、Home、End でスクロールする。使ったかを返す。
	pub(crate) fn scroll_key(&mut self, event: &KeyEvent) -> bool {
		let modifiers = event.modifiers;

		// 入力欄にフォーカスがある間は、欄がこれらのキーを使う。
		if !event.down || modifiers.shortcut() || modifiers.alt || self.focused_input().is_some() {
			return false;
		}

		let Some((unit, direction)) = key_motion(event) else {
			return false;
		};
		let center = Point {
			x: self.viewport.width / 2.0,
			y: self.viewport.height / 2.0,
		};
		let starts = [
			self.tree.interaction.focus,
			self.input.mouse.and_then(|point| hit(&self.tree, point)),
			hit(&self.tree, center),
		];
		// 横にだけ動く要素では、ページ単位のキーで横に動かす。
		let sideways = Point {
			x: direction.y,
			y: direction.x,
		};
		let directions = match unit {
			Unit::Line => vec![direction],
			_ => vec![direction, sideways],
		};

		for start in starts.into_iter().flatten() {
			for direction in &directions {
				if let Some(id) = self.key_target(start, *direction) {
					self.start_glide(id, unit, *direction);
					return true;
				}
			}
		}

		false
	}

	/// キーで動かす要素を返す。端に着いた要素しかなければ、その一番内側を返す。
	fn key_target(&self, start: NodeId, direction: Point) -> Option<NodeId> {
		let is_scrollable = |id: &NodeId| {
			let range = self.user_range(*id).size();

			range.x * direction.x.abs() + range.y * direction.y.abs() > 0.0
		};
		let path: Vec<NodeId> = (self.scroll_chain(start, direction).into_iter())
			.filter(is_scrollable)
			.collect();
		let moves = |id: &&NodeId| {
			let (new, _) = self.scroll_step(**id, direction);

			new != self.tree.nodes[*id].layout.scroll
		};

		path.iter().find(moves).or(path.first()).copied()
	}

	/// キーが示す位置への移動を始める。続けて押したら、向かっている位置からさらに進める。
	fn start_glide(&mut self, id: NodeId, unit: Unit, direction: Point) {
		let range = self.user_range(id);
		let layout = &self.tree.nodes[&id].layout;
		let (now, size) = (layout.scroll, layout.rect);
		let gliding = (self.input.scrolling.glides.iter()).find(|glide| glide.target == id);
		let from = gliding.map_or(now, |glide| glide.to);
		let amount = match unit {
			Unit::Line => Point { x: LINE, y: LINE },
			Unit::Page => Point {
				x: size.width * PAGE,
				y: size.height * PAGE,
			},
			Unit::End => range.size(),
		};
		let by = zip(direction, amount, |direction, amount| direction * amount);
		let to = range.clamp(zip(from, by, |from, by| from + by));

		self.stop_scroller(id);

		// 決まった位置に止まる要素では、キーでも途中で止めない。
		match self.snap_step(id, from, to, direction) {
			Some(to) => self.start_snap(id, to),
			None => self.glide_to(id, to),
		}
	}
}
