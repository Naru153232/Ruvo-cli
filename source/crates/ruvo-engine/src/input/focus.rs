//! 配置変更後のフォーカスと、選択位置を見せるスクロール。

use super::{
	AUTO_SCROLL_STEP, AutoScroll, Selecting, TOUCH_SLOP, input_available, is_focusable, position,
};
use crate::autoscroll;
use crate::containing::ancestors;
use crate::engine::Engine;
use crate::hit::{screen_rect, scroll_range};
use ruvo_platform::{JsEngine, NodeId, Platform, Point, Rect, TextSystem, Time};

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 切り替え前の画面や無効になった要素がキー入力を受け続けないようにする。
	fn release_hidden_focus(&mut self) {
		self.return_focus();

		let Some(id) = self.tree.interaction.focus else {
			return;
		};

		if !input_available(&self.tree, id) {
			self.focus(None, false);
		}
	}

	/// フォーカスした要素が消えた範囲に残る、最初の操作できる要素へフォーカスを移す。
	fn return_focus(&mut self) {
		let Some(scope) = self.tree.focus_return.take() else {
			return;
		};

		// アプリが別の要素へ移していたら、そちらを残す。
		if self.tree.interaction.focus.is_some() || self.tree.get(scope).is_none() {
			return;
		}

		let mut stack = vec![scope];

		while let Some(id) = stack.pop() {
			if is_focusable(&self.tree, id) && input_available(&self.tree, id) {
				let by_keyboard = self.tree.interaction.focus_visible;

				self.focus(Some(id), by_keyboard);
				return;
			}

			stack.extend(self.tree.nodes[&id].children.iter().rev());
		}
	}

	/// 保存やイベントで表示が変わり、描画より先に次のキーが届いたときにも更新する。
	pub(crate) fn refresh_input_focus(&mut self) {
		if !self.tree.restyle.is_empty() || self.tree.needs_layout {
			self.update_layout(self.platform.now());
		}

		self.release_hidden_focus();
	}

	/// 配置の後に、ホバーと、フォーカスした要素の位置を合わせる。
	pub(crate) fn after_layout(&mut self) {
		self.release_hidden_focus();

		let typing = self.input.typing_control;

		self.input.typing_control = typing.filter(|id| input_available(&self.tree, *id));

		let shown = self.tree.interaction.focus.or(self.input.typing_control);

		if std::mem::take(&mut self.input.reveal_focus)
			&& let Some(id) = shown
		{
			self.reveal(id);
		}

		if self.input.presses.is_empty() {
			self.update_hover();
		}

		self.update_text_input();
		self.settle_selection();
	}

	/// 要素が見えるように、祖先をスクロールする。
	fn reveal(&mut self, id: NodeId) {
		self.reveal_area(id, |engine, id| Some(screen_rect(&engine.tree, id)));
	}

	/// 要素の中の `area` が見えるように、祖先をスクロールする。祖先が動くたびに位置を求め直す。
	pub(crate) fn reveal_area(
		&mut self,
		id: NodeId,
		area: impl Fn(&mut Self, NodeId) -> Option<Rect>,
	) {
		// 画面に固定した要素の外側のように、スクロールしても見え方が変わらない祖先は動かさない。
		let holding: Vec<NodeId> = ancestors(&self.tree, id)
			.filter(|(_, holds)| *holds)
			.map(|(ancestor, _)| ancestor)
			.collect();

		for ancestor in holding {
			// `scroll` の通知を受けたアプリが、消していることがある。
			if self.tree.get(id).is_none() || self.tree.get(ancestor).is_none() {
				return;
			}

			let range = scroll_range(&self.tree, ancestor, &self.viewport);

			if range.size() == Point::default() {
				continue;
			}

			let Some(item) = area(self, id) else {
				return;
			};
			let view = screen_rect(&self.tree, ancestor);
			let is_root = Some(ancestor) == self.tree.root;
			let hidden = if is_root {
				self.viewport.keyboard_height
			} else {
				0.0
			};
			let shift = |start: f32, end: f32, from: f32, to: f32| match () {
				_ if start < from => start - from,
				_ if end > to => (end - to).min(start - from),
				_ => 0.0,
			};
			let by = Point {
				x: shift(item.x, item.right(), view.x, view.right()),
				y: shift(item.y, item.bottom(), view.y, view.bottom() - hidden),
			};

			self.scroll_node(ancestor, by);
		}
	}

	/// 選択のドラッグが端に近いとき、動かす要素を返す。押しただけで動かしていなければ `None`。
	pub(super) fn next_auto_scroll(&self) -> Option<AutoScroll> {
		let press = self.input.presses.values().find(|press| {
			let moved = (press.last.x - press.start.x).hypot(press.last.y - press.start.y);

			press.selecting.is_some() && moved > TOUCH_SLOP
		})?;
		let (selecting, point) = (press.selecting?, position(&press.last));
		let from = match selecting {
			Selecting::Input(id) => id,
			Selecting::Text => self.tree.interaction.selection.as_ref()?.anchor_owner(),
		};
		// 画面に固定した要素の中からは、後ろの画面を動かさない。
		let holding = ancestors(&self.tree, from)
			.filter(|(_, holds)| *holds)
			.map(|(ancestor, _)| ancestor);

		std::iter::once(from).chain(holding).find_map(|target| {
			let speed = autoscroll::speed(self.visible_area(target), point);
			let (new, _) = self.scroll_step(target, speed);
			let moves = new != self.tree.nodes[&target].layout.scroll;

			moves.then_some(AutoScroll {
				target,
				speed,
				selecting,
				point,
			})
		})
	}

	/// 要素の枠のうち、画面とキーボードに隠れていない部分を返す。
	fn visible_area(&self, id: NodeId) -> Rect {
		let rect = screen_rect(&self.tree, id);
		let height = self.viewport.height - self.viewport.keyboard_height;
		let (left, top) = (rect.x.max(0.0), rect.y.max(0.0));
		let right = rect.right().min(self.viewport.width);
		let bottom = rect.bottom().min(height);

		Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
	}

	/// 選択のドラッグが端にある間、スクロールを進めて選択を広げる。
	pub(crate) fn auto_scroll(&mut self, now: Time) {
		let Some(last) = self.input.auto_scroll.take() else {
			return;
		};
		let Some(step) = self.next_auto_scroll() else {
			return;
		};
		let elapsed = (now - last).clamp(0.0, AUTO_SCROLL_STEP) as f32;
		let delta = Point {
			x: step.speed.x * elapsed,
			y: step.speed.y * elapsed,
		};

		self.input.auto_scroll = Some(now);
		let old = self.tree.nodes[&step.target].layout.scroll;
		let (new, _) = self.scroll_step(step.target, delta);

		if new == old {
			return;
		}

		self.scroll_node(
			step.target,
			Point {
				x: new.x - old.x,
				y: new.y - old.y,
			},
		);

		match step.selecting {
			// `scroll` の通知の中で、アプリがフォーカスを移すことがある。
			Selecting::Input(input) if self.focused_input() == Some(input) => {
				self.place_caret(input, step.point, true);
			}
			Selecting::Input(_) => {}
			Selecting::Text => self.extend_selection(step.point),
		}
	}
}
