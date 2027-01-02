//! CSS の動きの終了と取り消しを集め、描画後に受け取り先の要素へ渡す。

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ruvo_platform::{JsEngine, NodeId, Platform, TextSystem, Time};
use serde_json::{Value, json};

use super::{Next, NodeMotion, PROPERTIES, Playing, Running};
use crate::engine::Engine;
use crate::pseudo;
use crate::tree::{ElementData, Tree};

const LISTENERS: [&str; 4] = [
	"onAnimationEnd",
	"onAnimationCancel",
	"onTransitionEnd",
	"onTransitionCancel",
];
const REQUEST: &str = "data-ruvo-motion-end";

/// 要素ごとの通知先と、退場のために自身と子孫の動きの完了を待つ要素。
#[derive(Default)]
pub(crate) struct MotionEvents {
	listeners: BTreeSet<NodeId>,
	waiting: BTreeMap<NodeId, u64>,
	pending: Vec<(NodeId, Vec<Notice>)>,
}

/// 1 要素の 1 回の計算で生じた通知。購読がないときは領域を確保しない。
#[derive(Default)]
pub(crate) struct Changes {
	listening: bool,
	notices: Vec<Notice>,
}

enum Subject {
	Animation(Rc<str>),
	Transition(&'static str),
}

struct Notice {
	subject: Subject,
	cancelled: bool,
	seconds: f64,
}

impl MotionEvents {
	/// 動きの通知にだけ使う属性を受け取る。同じ依頼を再送しても通知済みなら待ち直さない。
	pub(crate) fn set_prop(
		&mut self,
		id: NodeId,
		element: &mut ElementData,
		name: &str,
		value: &Value,
	) -> bool {
		let watch = matches!(name, REQUEST | "onMotionEnd");

		if !watch && !LISTENERS.contains(&name) {
			return false;
		}

		if element.props.get(name) == Some(value) {
			return true;
		}

		if value.is_null() {
			element.props.remove(name);
		} else {
			element.props.insert(name, value.clone());
		}

		let listens = |name| element.props.get(name).and_then(Value::as_bool) == Some(true);

		if watch {
			let token = element.props.get(REQUEST).and_then(Value::as_u64);

			if let Some(token @ 1..=9_007_199_254_740_991) = token
				&& listens("onMotionEnd")
			{
				self.waiting.insert(id, token);
			} else {
				self.waiting.remove(&id);
			}
		} else if LISTENERS.into_iter().any(listens) {
			self.listeners.insert(id);
		} else {
			self.listeners.remove(&id);
		}

		true
	}

	/// 要素の破棄後は、同じ番号の新しい要素にも古い通知を送らない。
	pub(crate) fn remove(&mut self, id: NodeId) {
		self.waiting.remove(&id);

		if self.listeners.remove(&id) {
			self.pending.retain(|(node, _)| pseudo::origin(*node) != id);
		}
	}

	/// 擬似要素の通知も元の要素で受け取る。
	pub(crate) fn changes(&self, id: NodeId) -> Changes {
		Changes {
			listening: self.listeners.contains(&pseudo::origin(id)),
			notices: Vec::new(),
		}
	}

	/// スタイル計算中には JS を呼ばず、確定した描画の後に渡す。
	pub(crate) fn queue(&mut self, id: NodeId, changes: Changes) {
		if !changes.notices.is_empty() {
			self.pending.push((id, changes.notices));
		}
	}

	/// 入力の当たり判定が先に動きを進めたときも通知のための描画を残す。
	pub(crate) fn is_pending(&self) -> bool {
		!self.pending.is_empty()
	}
}

impl Changes {
	/// 途中で消えた遷移は、実際に再生した部分だけを知らせる。
	pub(super) fn transition(&mut self, running: &Running, cancel_at: Option<Time>) {
		if !self.listening {
			return;
		}

		let name = PROPERTIES[running.property].name;
		let cancelled = cancel_at.is_some();
		// 角の半径や変形の原点は、同じ CSS プロパティを複数の軸に分けて計算する。
		if self.notices.iter().any(|notice| {
			matches!(notice.subject, Subject::Transition(other) if other == name)
				&& notice.cancelled == cancelled
		}) {
			return;
		}

		let duration = f64::from(running.timing.duration);
		let elapsed =
			cancel_at.map_or(duration, |now| (now - running.begin()).clamp(0.0, duration));

		self.notices.push(Notice {
			subject: Subject::Transition(name),
			cancelled,
			seconds: elapsed / 1000.0,
		});
	}

	/// 待ち時間と一時停止を除き、実際に再生した回数分の秒数を知らせる。
	pub(super) fn animation(&mut self, playing: &Playing, cancel_at: Option<Time>) {
		if !self.listening || playing.finished {
			return;
		}

		let duration = f64::from(playing.spec.timing.duration) * f64::from(playing.spec.iterations);
		let elapsed = cancel_at.map_or(duration, |now| {
			(playing.held.unwrap_or(now) - playing.begin())
				.max(0.0)
				.min(duration)
		});

		if elapsed.is_finite() {
			self.notices.push(Notice {
				subject: Subject::Animation(playing.spec.name.clone()),
				cancelled: cancel_at.is_some(),
				seconds: elapsed / 1000.0,
			});
		}
	}
}

impl NodeMotion {
	/// 待ち時間も動きに含め、終了時刻のない無限再生と一時停止は退場を妨げない。
	fn has_finite_motion(&self) -> bool {
		self.active.as_ref().is_some_and(|active| {
			!active.transitions.is_empty()
				|| active.animations.iter().any(|playing| {
					!playing.finished && !playing.spec.paused && playing.spec.iterations.is_finite()
				})
		})
	}
}

impl Tree {
	/// 動きを進めた結果から、次に進める時期を記録する。
	pub(crate) fn schedule_motion(&mut self, id: NodeId, next: Next) {
		match next {
			Next::Frame => self.moving.insert(id),
			_ => self.moving.remove(&id),
		};

		match next {
			Next::At(time) => self.delayed.insert(id, time),
			_ => self.delayed.remove(&id),
		};
	}

	/// 待ち時間の終わった動きを、毎フレーム進める一覧に移す。
	pub(crate) fn start_delayed_motion(&mut self, now: Time) {
		let moving = &mut self.moving;

		self.delayed.retain(|id, time| {
			let waits = now < *time;

			if !waits {
				moving.insert(*id);
			}

			waits
		});
	}

	/// 待っている動きのうち、最も早く始まる時刻を返す。
	pub(crate) fn next_motion(&self) -> Option<Time> {
		self.delayed.values().copied().reduce(f64::min)
	}

	/// 動いている途中か、始まるのを待っている要素かを返す。
	pub(crate) fn is_in_motion(&self, id: NodeId) -> bool {
		self.moving.contains(&id) || self.delayed.contains_key(&id)
	}

	/// 退場を待つときだけ、動いているか始まりを待つ要素から親をたどる。
	/// 大きな一覧の全行は調べない。
	fn waits_for_motion(&self, id: NodeId) -> bool {
		self.moving
			.iter()
			.chain(self.delayed.keys())
			.any(|&moving| {
				self.get(moving)
					.is_some_and(|node| node.motion.has_finite_motion())
					&& self.path(moving).any(|parent| parent == id)
			})
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 前の通知で破棄された要素や、購読が外れた種類の JSON は作らない。
	fn emit_motion_notice(&mut self, source: NodeId, notice: Notice) {
		let id = pseudo::origin(source);
		let pseudo = match source {
			_ if source == id => "",
			_ if source == pseudo::id(id, 0) => "::before",
			_ => "::after",
		};
		let (kind, listener) = match (&notice.subject, notice.cancelled) {
			(Subject::Animation(_), false) => ("animationend", "onAnimationEnd"),
			(Subject::Animation(_), true) => ("animationcancel", "onAnimationCancel"),
			(Subject::Transition(_), false) => ("transitionend", "onTransitionEnd"),
			(Subject::Transition(_), true) => ("transitioncancel", "onTransitionCancel"),
		};
		let Some(element) = self.tree.get(id).and_then(|node| node.element()) else {
			return;
		};

		if element.props.get(listener).and_then(Value::as_bool) != Some(true)
			|| !self.tree.is_shown(id)
		{
			return;
		}

		let mut detail = json!({ "elapsedTime": notice.seconds, "pseudoElement": pseudo });

		match notice.subject {
			Subject::Animation(name) => detail["animationName"] = json!(&*name),
			Subject::Transition(name) => detail["propertyName"] = json!(name),
		}

		self.emit(id, kind, detail);
	}

	/// 個別の終了・取り消しを先に送り、全体が止まった依頼を一度ずつ完了する。
	pub(crate) fn emit_motion_events(&mut self) {
		for (source, notices) in std::mem::take(&mut self.tree.motion_events.pending) {
			for notice in notices {
				self.emit_motion_notice(source, notice);
			}
		}

		// 通知でスタイルが変わったときは、次の描画で新しい動きも含めて調べる。
		if self.dirty || self.tree.motion_events.waiting.is_empty() {
			return;
		}

		let mut ready = Vec::new();

		for (&id, &token) in &self.tree.motion_events.waiting {
			if self.tree.is_shown(id) && !self.tree.waits_for_motion(id) {
				ready.push((id, token));
			}
		}

		for (id, token) in ready {
			let waiting = &mut self.tree.motion_events.waiting;

			if waiting.get(&id) == Some(&token) {
				waiting.remove(&id);
				self.emit(id, "motionend", json!({ "token": token }));
			}
		}
	}
}
