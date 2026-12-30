//! 入力欄の中の文字を、指で選ぶ。
//!
//! 主な機能
//! - 長押しした単語の選択と、空の欄でのメニューの位置
//! - 選択した両端の位置と、つまみによる変更
//!
//! 位置は表示した文字の選択と同じ形でホストに伝え、つまみとメニューを共用する。

use ruvo_platform::{
	JsEngine, NodeId, Platform, Point, Rect, TextPosition, TextSelection, TextSystem,
};

use crate::engine::Engine;
use crate::input::focus_target;
use crate::paint::shown_range;
use crate::selection::SelectionEnd;

/// 指で選び始めた入力欄。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchEdit {
	input: NodeId,
	/// 長押しした直後のキャレットの位置。何も選んでいなければ、ここにある間だけメニューを出す。
	caret: usize,
}

/// 欄からはみ出したキャレットを、欄の端に寄せる。
fn keep_inside(caret: Rect, area: Rect) -> Rect {
	let right = (area.x + area.width - caret.width).max(area.x);
	let bottom = (area.y + area.height - caret.height).max(area.y);

	Rect {
		x: caret.x.clamp(area.x, right),
		y: caret.y.clamp(area.y, bottom),
		..caret
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 長押しした入力欄にフォーカスを移し、単語を選ぶ。入力欄でなければ `false` を返す。
	pub(crate) fn select_input_word(&mut self, target: NodeId, point: Point) -> bool {
		let is_input = |engine: &Self| {
			let node = engine.tree.get(target);

			node.is_some_and(|node| node.is_text_field())
		};

		if !self.platform.edits_text_by_touch() || !is_input(self) {
			return false;
		}

		self.focus(focus_target(&self.tree, target), false);
		self.refresh_input_focus();

		// フォーカスの通知を受けたアプリが、欄を消すか別の欄へ移すことがある。
		if self.focused_input() != Some(target) {
			return true;
		}

		self.place_caret(target, point, false);
		self.select_word(target);
		self.input.touch_edit = self.editor(target).map(|editor| TouchEdit {
			input: target,
			caret: editor.caret(),
		});
		true
	}

	/// 指で選んでいる入力欄を返す。
	pub(crate) fn touched_input(&self) -> Option<NodeId> {
		let input = self.input.touch_edit?.input;

		(self.focused_input() == Some(input)).then_some(input)
	}

	/// 入力欄で選んだ両端を返す。何も選んでいなければ、どちらもキャレットの位置になる。
	///
	/// 欄を離れるか、選ばずにキャレットが動いたら、指での選択を終える。
	pub(crate) fn input_area(&mut self) -> Option<TextSelection> {
		let touch = self.input.touch_edit?;
		let range = self
			.touched_input()
			.and_then(|id| self.editor(id))
			.map(|editor| editor.selection())
			.filter(|range| !range.is_empty() || range.start == touch.caret);
		let Some(range) = range else {
			self.input.touch_edit = None;
			return None;
		};
		let (layout, origin, inner) = self.input_layout(touch.input)?;

		if range.is_empty() {
			let caret = keep_inside(self.caret_rect(touch.input)?, inner);

			return Some(TextSelection {
				start: caret,
				end: caret,
			});
		}

		let node = self.tree.get(touch.input)?;
		let element = node.element()?;
		let text = element.editor.as_ref()?.text();
		let shown = shown_range(element, &node.style, text, range);
		let place = |offset, line_end| {
			let caret = layout.caret_at(TextPosition { offset, line_end });

			keep_inside(caret.offset(origin.x, origin.y), inner)
		};

		Some(TextSelection {
			start: place(shown.start, false),
			end: place(shown.end, true),
		})
	}

	/// 動かす端をキャレットにする。
	pub(crate) fn hold_input(&mut self, end: SelectionEnd) {
		self.edit_focused(|editor| {
			let range = editor.selection();

			match end {
				SelectionEnd::Start => editor.select(range.end, range.start),
				SelectionEnd::End => editor.select(range.start, range.end),
			}
		});
		self.platform.text_input_changed();
	}

	/// 動かしている端を点へ移す。つまみが消えないよう、最後の1文字は選んだままにする。
	pub(crate) fn extend_input(&mut self, input: NodeId, point: Point) {
		let offset = self.position_at(input, point).offset;
		let Some(editor) = self.editor(input) else {
			return;
		};
		let range = editor.selection();
		let anchor = match editor.caret() == range.start {
			true => range.end,
			false => range.start,
		};

		if offset != anchor {
			self.place_caret(input, point, true);
		}
	}
}
