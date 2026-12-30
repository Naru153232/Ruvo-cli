//! 文字を配置した結果を使って、入力欄のキャレットを動かす。
//!
//! 主な機能
//! - 複数行の欄の、行ごとの移動とスクロール
//! - 右から左へ書く文字を含む欄の、見た目の左右への移動

use ruvo_platform::{
	JsEngine, NodeId, Platform, Point, TextLayout, TextPosition, TextStep, TextSystem,
};

use crate::edit::{EditCommand, Motion, has_right_to_left};
use crate::engine::Engine;
use crate::paint::{shown_range, shown_text, source_offset};

/// 行の端より外側を指す、横の位置。
const OUTSIDE: f32 = 1e6;

/// 動かした先と、続けて上下に動くときに保つ横の位置。
type Target = (TextPosition, Option<f32>);

/// キャレットを動かす前の状態。位置はどれも、画面に出す文字での位置。
struct Start<'a> {
	layout: &'a dyn TextLayout,
	text: &'a str,
	caret: TextPosition,
	/// 選択を始めた位置。範囲を広げる移動では、キャレットと同じ値にする。
	anchor: usize,
	/// 続けて上下に動いているときの、横の位置。
	column: Option<f32>,
}

impl Start<'_> {
	/// 見た目の左右へ動かした先を返す。左右の移動でなければ `None`。
	fn sideways(&self, to: Motion) -> Option<Target> {
		let step = match to {
			Motion::Left => TextStep::Left,
			Motion::Right => TextStep::Right,
			Motion::WordLeft => TextStep::WordLeft,
			Motion::WordRight => TextStep::WordRight,
			_ => return None,
		};

		// 選択を解くときは、見た目でその側にある端へ移る。
		if self.anchor != self.caret.offset && matches!(to, Motion::Left | Motion::Right) {
			let offset = self.selection_edge(to == Motion::Left);

			return Some((edge(offset), None));
		}

		Some((self.layout.step(self.caret, step)?, None))
	}

	/// 選択範囲の、見た目で左か右の端を返す。複数の行にまたがるときは、文字の順で決める。
	fn selection_edge(&self, left: bool) -> usize {
		let (start, end) = (
			self.anchor.min(self.caret.offset),
			self.anchor.max(self.caret.offset),
		);
		let (first, last) = (self.layout.caret(start), self.layout.caret(end));
		let is_reversed = first.y == last.y && first.x > last.x;

		match left != is_reversed {
			true => start,
			false => end,
		}
	}

	/// 行ごとの移動の行き先を返す。行によらない移動では `None`。
	fn by_line(&self, to: Motion) -> Option<Target> {
		let caret = self.layout.caret_at(self.caret);
		let middle = caret.y + caret.height / 2.0;
		let (above, below) = (middle - caret.height, middle + caret.height);
		let column = self.column.unwrap_or(caret.x);
		let at = |x, y| self.layout.position_at(Point { x, y });
		let line_edge = |step, outside| {
			let known = self.layout.step(self.caret, step);

			known.unwrap_or_else(|| at(outside, middle))
		};

		Some(match to {
			Motion::Start => (line_edge(TextStep::LineStart, -OUTSIDE), None),
			Motion::End => (line_edge(TextStep::LineEnd, OUTSIDE), None),
			Motion::Up if above < 0.0 => (edge(0), Some(column)),
			Motion::Up => (at(column, above), Some(column)),
			Motion::Down if below > self.layout.size().height => {
				(edge(self.text.len()), Some(column))
			}
			Motion::Down => (at(column, below), Some(column)),
			_ => return None,
		})
	}
}

/// 次の文字の側の位置を作る。
fn edge(offset: usize) -> TextPosition {
	TextPosition {
		offset,
		line_end: false,
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 配置の結果を使う移動と削除を行う。文字の順だけで決まる命令なら、何もせずに `false` を返す。
	pub(crate) fn edit_lines(&mut self, command: EditCommand) -> bool {
		let (to, extend) = match command {
			EditCommand::Move { to, extend } => (to, extend),
			EditCommand::DeleteToStart => (Motion::Start, false),
			_ => return false,
		};

		self.refresh_input_focus();

		let Some(id) = self.focused_input() else {
			return false;
		};
		let Some((position, column)) = self.line_target(id, to, extend) else {
			return false;
		};

		self.edit_focused(|editor| {
			if command != EditCommand::DeleteToStart {
				editor.move_to(position, extend, column);
				return;
			}

			let start = position.offset;

			// 行の先頭では、前の行とつなげる。
			if !editor.selection().is_empty() || start >= editor.caret() {
				editor.run(EditCommand::Backspace);
			} else {
				editor.replace(Some(start..editor.caret()), "");
			}
		});
		true
	}

	/// 配置の結果を使って、移動の行き先を求める。文字の順だけで決まる移動では `None`。
	fn line_target(&mut self, id: NodeId, to: Motion, extend: bool) -> Option<Target> {
		let (layout, _, _) = self.input_layout(id)?;
		let node = self.tree.get(id)?;
		let (element, style) = (node.element()?, &node.style);
		let editor = element.editor.as_ref()?;
		let selection = editor.selection();
		let shown = shown_text(element, style, editor.text());
		let anchor = match editor.caret() == selection.start {
			_ if extend => editor.caret(),
			true => selection.end,
			false => selection.start,
		};
		// 隠した文字は「•」で並ぶので、元の文字とは位置が違う。
		let to_shown = |offset| shown_range(element, style, editor.text(), offset..offset).start;
		let to_source = |(position, column): Target| {
			let offset = source_offset(element, style, editor.text(), position.offset);

			(TextPosition { offset, ..position }, column)
		};
		let start = Start {
			layout: &*layout,
			text: &shown,
			caret: TextPosition {
				offset: to_shown(editor.caret()),
				line_end: editor.at_line_end(),
			},
			anchor: to_shown(anchor),
			column: editor.column(),
		};

		// 隠した文字は「•」で並ぶので、文字の順に動かす。
		if has_right_to_left(&shown)
			&& let Some(target) = start.sideways(to)
		{
			return Some(to_source(target));
		}

		if editor.is_multiline() {
			start.by_line(to).map(to_source)
		} else {
			None
		}
	}

	/// 編集した後に、キャレットが見えるまで欄の中をスクロールする。
	pub(crate) fn reveal_caret(&mut self, id: NodeId) {
		let Some(caret) = self.caret_rect(id) else {
			return;
		};
		let Some((_, _, view)) = self.input_layout(id) else {
			return;
		};

		// 欄がキャレットより低いときは、上端を合わせる。
		let shift = |start: f32, end: f32, from: f32, to: f32| match () {
			_ if start < from => start - from,
			_ if end > to => (end - to).min(start - from),
			_ => 0.0,
		};

		self.scroll_node(
			id,
			Point {
				x: shift(caret.x, caret.right(), view.x, view.right()),
				y: shift(caret.y, caret.bottom(), view.y, view.bottom()),
			},
		);
	}
}
