//! `ref` からの要素への操作。新しい内容の配置が決まってから行う。

use ruvo_platform::{JsEngine, NodeId, Platform, Point, TextSystem};
use serde_json::json;

use crate::engine::Engine;
use crate::hit::{screen_rect, scroll_range};
use crate::input::focus_target;

/// 一度の配置では届かない大きさ。範囲の端に丸められる。
const END: f32 = 1.0e9;

/// 要素への操作。
pub(crate) enum Command {
	Focus,
	Blur,
	/// 省いた方向は変えない。最後の値が `true` なら滑らかに移る。
	ScrollTo(Option<f32>, Option<f32>, bool),
	ScrollToEnd(bool),
	FlashScrollIndicators,
	/// 位置と大きさを、番号を付けて返す。
	Measure(u64),
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// ためた操作を順に行う。消えた要素への操作は捨てる。
	pub(crate) fn run_commands(&mut self) {
		for (id, command) in std::mem::take(&mut self.commands) {
			if self.tree.get(id).is_some() {
				self.run_command(id, command);
			}
		}
	}

	/// 進行中の動きを止めて、`to` へ移る。
	fn move_scroll(&mut self, id: NodeId, to: Point, animated: bool) {
		self.stop_scroller(id);

		// 慣性を止めた通知で、アプリが要素を消すことがある。
		let Some(node) = self.tree.get(id) else {
			return;
		};
		let now = node.layout.scroll;

		if animated {
			let to = scroll_range(&self.tree, id, &self.viewport).clamp(to);

			self.glide_to(id, to);
			return;
		}

		self.scroll_node(
			id,
			Point {
				x: to.x - now.x,
				y: to.y - now.y,
			},
		);
	}

	/// 操作を1つ行う。
	fn run_command(&mut self, id: NodeId, command: Command) {
		match command {
			Command::Focus => {
				// 重ねた部品の後ろには、フォーカスを移さない。
				let inside = crate::modal::top_modal(&self.tree)
					.is_none_or(|modal| self.tree.path(id).any(|node| node == modal));

				if inside && focus_target(&self.tree, id) == Some(id) {
					self.focus(Some(id), true);
				}
			}
			Command::Blur => {
				if self.tree.interaction.focus == Some(id) {
					self.focus(None, false);
				}
			}
			Command::ScrollTo(x, y, animated) => {
				let now = self.tree.nodes[&id].layout.scroll;
				let to = Point {
					x: x.unwrap_or(now.x),
					y: y.unwrap_or(now.y),
				};

				self.move_scroll(id, to, animated);
			}
			Command::ScrollToEnd(animated) => {
				self.move_scroll(id, Point { x: END, y: END }, animated);
			}
			Command::Measure(token) => {
				let own = self.tree.nodes[&id].layout.rect;
				let page = screen_rect(&self.tree, id);
				let payload = json!({
					"token": token,
					"x": own.x,
					"y": own.y,
					"width": own.width,
					"height": own.height,
					"pageX": page.x,
					"pageY": page.y,
				});

				self.emit(id, "measured", payload);
			}
			Command::FlashScrollIndicators => self.show_bar(id),
		}
	}
}
