//! 2本の指と、トラックパッドによる拡大と回転。
//!
//! 始まりをアプリが使うと答えたときだけ、2本の指をスクロールやクリックから切り離す。

use ruvo_platform::{
	GestureEvent, GesturePhase, JsEngine, NodeId, Platform, Point, PointerEvent, PointerKind,
	TextSystem,
};
use serde_json::{Value, json};

use super::{input_available, pointer_payload, position};
use crate::engine::Engine;
use crate::hit::hit;

/// 進行中の拡大と回転。
pub(super) struct Gesture {
	target: NodeId,
	source: Source,
	center: Point,
	/// 始めたときを1とする倍率。
	scale: f32,
	/// 始めたときからの角度。時計回りの度。
	rotation: f32,
}

/// 操作に使う装置。
enum Source {
	Touch {
		fingers: [Finger; 2],
		/// 始めたときの指の間隔。
		distance: f32,
	},
	/// 拡大と回転は別々に始まり、重なることがある。続いている数を持つ。
	Trackpad(u32),
}

/// 触れている指。
#[derive(Clone, Copy)]
struct Finger {
	id: u64,
	at: Point,
}

/// 2本の指の間隔、角度、中央を返す。角度は時計回りの度。
fn measure([a, b]: &[Finger; 2]) -> (f32, f32, Point) {
	let (x, y) = (b.at.x - a.at.x, b.at.y - a.at.y);
	let center = Point {
		x: (a.at.x + b.at.x) / 2.0,
		y: (a.at.y + b.at.y) / 2.0,
	};

	// 指が重なっても、倍率が無限にならないようにする。
	(x.hypot(y).max(1.0), y.atan2(x).to_degrees(), center)
}

/// 角度の差を、-180度から180度までにする。
fn turn(from: f32, to: f32) -> f32 {
	(to - from + 180.0).rem_euclid(360.0) - 180.0
}

impl Gesture {
	/// アプリに渡す値を作る。
	fn payload(&self) -> Value {
		json!({
			"x": self.center.x,
			"y": self.center.y,
			"scale": self.scale,
			"rotation": self.rotation,
		})
	}

	/// 操作している要素が消えるなら、残る祖先へ移す。
	pub(super) fn keep(&mut self, removed: impl Fn(NodeId) -> bool, parent: NodeId) {
		if removed(self.target) {
			self.target = parent;
		}
	}

	/// この指を使っているかを返す。
	fn uses(&self, id: u64) -> bool {
		match &self.source {
			Source::Touch { fingers, .. } => fingers.iter().any(|finger| finger.id == id),
			Source::Trackpad(_) => false,
		}
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 指が2本になったら、拡大と回転を始めるかをアプリに尋ねる。
	pub(super) fn start_touch_gesture(&mut self) {
		if self.input.gesture.is_some() || self.input.presses.len() < 2 {
			return;
		}

		let mut touches =
			(self.input.presses.iter()).filter(|(_, press)| press.last.kind == PointerKind::Touch);
		let (Some(one), Some(two), None) = (touches.next(), touches.next(), touches.next()) else {
			return;
		};
		let selects = (self.input.presses.values()).any(|press| press.selecting.is_some());

		if selects {
			return;
		}

		// 2本を番号順にする。回転角の基準と取り消しの通知順は指を置いた順に左右されない。
		let [(&first, a), (&second, b)] = if one.0 < two.0 {
			[one, two]
		} else {
			[two, one]
		};
		let path: Vec<NodeId> = self.tree.path(b.target).collect();
		let common = self.tree.path(a.target).find(|id| path.contains(id));
		let Some(target) = common else {
			return;
		};
		let fingers = [
			Finger {
				id: first,
				at: position(&a.last),
			},
			Finger {
				id: second,
				at: position(&b.last),
			},
		];
		let (distance, _, center) = measure(&fingers);

		if self.start_gesture(target, center, Source::Touch { fingers, distance }) {
			self.claim_finger(first);
			self.claim_finger(second);
			self.release_pull(Point::default());
		}
	}

	/// 始まりを伝え、アプリが使うなら記録する。
	fn start_gesture(&mut self, target: NodeId, center: Point, source: Source) -> bool {
		let gesture = Gesture {
			target,
			source,
			center,
			scale: 1.0,
			rotation: 0.0,
		};
		let used = input_available(&self.tree, target)
			&& self.emit(target, "gesturestart", gesture.payload());

		if used {
			self.input.gesture = Some(gesture);
		}

		used
	}

	/// 指を、押す操作とスクロールから切り離す。
	fn claim_finger(&mut self, id: u64) {
		let Some(press) = self.input.presses.get_mut(&id) else {
			return;
		};
		// スクロールを始めた指の取り消しは、既に伝えてある。
		let drag = press.scrolls;
		let cancels = drag.is_none() && !press.claimed;
		let (target, last) = (press.target, press.last);

		(press.clicks, press.claimed) = (false, true);
		(press.scrolls, press.long_press) = (None, None);
		self.set_active(&last, None);

		if let Some(drag) = drag.filter(|drag| self.dragging_fingers(drag.target) == 0) {
			self.loosen(drag.target);
			self.emit_position(drag.target, "scrollenddrag");
		}

		if cancels && self.tree.get(target).is_some() {
			let payload = pointer_payload(&self.tree, target, &last);

			self.emit(target, "pointercancel", payload);
		}
	}

	/// 指の動きを、拡大と回転に使う。使ったかを返す。
	pub(super) fn move_touch_gesture(&mut self, event: &PointerEvent) -> bool {
		let Some(gesture) = (self.input.gesture.as_mut()).filter(|gesture| gesture.uses(event.id))
		else {
			return false;
		};
		let Source::Touch { fingers, distance } = &mut gesture.source else {
			return false;
		};
		let (_, before, _) = measure(fingers);

		for finger in fingers.iter_mut().filter(|finger| finger.id == event.id) {
			finger.at = position(event);
		}

		let (length, after, center) = measure(fingers);

		gesture.scale = length / *distance;
		gesture.rotation += turn(before, after);
		gesture.center = center;

		if let Some(press) = self.input.presses.get_mut(&event.id) {
			press.last = *event;
		}

		self.report_gesture("gesturechange");
		true
	}

	/// 指が離れたら、その指を使う拡大と回転を終える。
	pub(super) fn end_touch_gesture(&mut self, id: u64) {
		if !(self.input.gesture.as_ref()).is_some_and(|gesture| gesture.uses(id)) {
			return;
		}

		// 残った指は、今の位置からスクロールを始められるようにする。
		for press in self.input.presses.values_mut() {
			press.start = position(&press.last);
		}

		self.finish_gesture();
	}

	/// 終わりを伝える。
	pub(super) fn finish_gesture(&mut self) {
		self.report_gesture("gestureend");
		self.input.gesture = None;
		self.settle_loose();
	}

	/// 今の値をアプリに伝える。
	fn report_gesture(&mut self, kind: &str) {
		if let Some(gesture) = &self.input.gesture
			&& self.tree.get(gesture.target).is_some()
		{
			let (target, payload) = (gesture.target, gesture.payload());

			self.emit(target, kind, payload);
		}
	}

	/// トラックパッドの拡大と回転を処理する。アプリが使ったかを返す。
	pub(crate) fn trackpad_gesture(&mut self, event: GestureEvent) -> bool {
		let center = Point {
			x: event.x,
			y: event.y,
		};

		if event.phase == GesturePhase::Began && self.input.gesture.is_none() {
			return hit(&self.tree, center).is_some_and(|target| {
				self.stop_scroll();
				self.start_gesture(target, center, Source::Trackpad(1))
			});
		}

		let Some(gesture) = &mut self.input.gesture else {
			return false;
		};
		let Source::Trackpad(count) = &mut gesture.source else {
			return false;
		};

		match event.phase {
			GesturePhase::Began => *count += 1,
			GesturePhase::Changed => {}
			GesturePhase::Ended => *count -= 1,
		}

		let ends = *count == 0;

		gesture.center = center;
		gesture.scale *= event.scale;
		gesture.rotation += event.rotation;

		match ends {
			true => self.finish_gesture(),
			false => self.report_gesture("gesturechange"),
		}

		true
	}
}
