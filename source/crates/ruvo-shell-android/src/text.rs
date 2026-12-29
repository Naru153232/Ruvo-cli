//! IME からの操作を、Engine の入力欄に対する操作へ直す。
//!
//! 主な機能
//! - 変換中の文字の設定と確定、キャレットの位置の計算
//! - 確定済みの文字を変換中に戻す指定
//! - 前後の文字の削除
//! - IME に伝える選択範囲と変換中の範囲
//!
//! 位置はすべて UTF-16 で数える。Android と Engine の数え方は同じである。

use std::ops::Range;

/// 編集中の欄の状態。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextState {
	pub text: String,
	pub selection: Range<usize>,
	pub composing: Option<Range<usize>>,
}

/// 編集できる入力欄。Engine が実装する。
pub trait TextEditor {
	/// 編集中の欄の状態を返す。編集中でなければ `None`。
	fn state(&self) -> Option<TextState>;

	/// 範囲を置き換え、キャレットを末尾に置く。範囲がなければ、変換中の文字か選択範囲を置き換える。
	fn replace_text(&mut self, range: Option<Range<usize>>, text: &str);

	/// 変換中の文字を置き換える。`selection` は `text` の先頭から数える。
	fn set_composing(&mut self, text: &str, selection: Range<usize>);

	/// 変換中の文字をそのまま確定する。
	fn finish_composing(&mut self);

	/// 選択範囲を変える。
	fn set_selection(&mut self, range: Range<usize>);
}

/// 1つの入力欄と IME のやり取り。
#[derive(Debug, Default)]
pub struct ImeSession {
	/// IME が変換中に戻すよう指定した、確定済みの文字の範囲。
	///
	/// Engine には同じ機能がないので、次の入力の直前に選択して置き換える。
	region: Option<Range<usize>>,
}

impl ImeSession {
	/// 文字を確定する。
	pub fn commit(&mut self, editor: &mut impl TextEditor, text: &str, cursor: i32) {
		let Some(start) = self.prepare(editor) else {
			return;
		};

		editor.replace_text(None, text);
		place_cursor(editor, start, utf16_len(text), cursor);
	}

	/// 変換中の文字を設定する。空なら変換中の文字を消す。
	pub fn compose(&mut self, editor: &mut impl TextEditor, text: &str, cursor: i32) {
		if text.is_empty() {
			self.commit(editor, text, cursor);
			return;
		}

		if self.prepare(editor).is_none() {
			return;
		}

		// 変換中の文字の外にはキャレットを置けないので、端に寄せる。
		let length = utf16_len(text);
		let caret = snap(
			text,
			cursor_offset(0, length, cursor).clamp(0, length as i64),
		);

		editor.set_composing(text, caret..caret);
	}

	/// 確定済みの範囲を変換中に戻す。文字は変えない。
	pub fn set_region(&mut self, editor: &impl TextEditor, start: i32, end: i32) {
		self.region = editor
			.state()
			.map(|state| ordered(&state.text, start, end))
			.filter(|range| !range.is_empty());
	}

	/// 変換を確定する。
	pub fn finish(&mut self, editor: &mut impl TextEditor) {
		self.region = None;
		editor.finish_composing();
	}

	/// 選択範囲を変える。変換中の範囲は変わらない。
	pub fn select(&mut self, editor: &mut impl TextEditor, start: i32, end: i32) {
		if let Some(state) = editor.state() {
			editor.set_selection(ordered(&state.text, start, end));
		}
	}

	/// 選択範囲と変換中の文字を残し、その前後を消す。
	///
	/// `code_points` が真なら、長さを UTF-16 ではなくコードポイントで数える。
	pub fn delete_surrounding(
		&mut self,
		editor: &mut impl TextEditor,
		before: i32,
		after: i32,
		code_points: bool,
	) {
		let Some(state) = editor.state() else {
			return;
		};
		let composing = self.region.clone().or(state.composing);
		let keep = match &composing {
			Some(range) => {
				state.selection.start.min(range.start)..state.selection.end.max(range.end)
			}
			None => state.selection.clone(),
		};
		let start = back(&state.text, keep.start, before, code_points);
		let end = forward(&state.text, keep.end, after, code_points);

		if (start, end) == (keep.start, keep.end) {
			return;
		}

		editor.finish_composing();

		// 後ろから消し、前の位置がずれないようにする。
		if end > keep.end {
			editor.replace_text(Some(keep.end..end), "");
		}

		if start < keep.start {
			editor.replace_text(Some(start..keep.start), "");
		}

		let removed = keep.start - start;
		let shift = |range: Range<usize>| range.start - removed..range.end - removed;

		editor.set_selection(shift(state.selection));
		self.region = composing.map(shift);
	}

	/// IME 以外が文字を変えた、または別の欄に移ったので、覚えた範囲を捨てる。
	pub fn reset(&mut self) {
		self.region = None;
	}

	/// 選択範囲の始まりと終わり、変換中の範囲の始まりと終わりを返す。ないものは -1。
	pub fn report(&self, editor: &impl TextEditor) -> [i32; 4] {
		let Some(state) = editor.state() else {
			return [-1; 4];
		};
		let index = |value: usize| i32::try_from(value).unwrap_or(i32::MAX);
		let pair = |range: Range<usize>| [index(range.start), index(range.end)];
		let [start, end] = pair(state.selection);
		let composing = self.region.clone().or(state.composing);
		let [from, to] = composing.map_or([-1, -1], pair);

		[start, end, from, to]
	}

	/// 覚えた範囲を選択し、これから置き換わる範囲の始まりを返す。編集中でなければ `None`。
	fn prepare(&mut self, editor: &mut impl TextEditor) -> Option<usize> {
		if let Some(region) = self.region.take() {
			editor.finish_composing();
			editor.set_selection(region);
		}

		let state = editor.state()?;

		Some(state.composing.unwrap_or(state.selection).start)
	}
}

/// 入れた文字を基準に、IME が指定した位置へキャレットを動かす。
fn place_cursor(editor: &mut impl TextEditor, start: usize, length: usize, cursor: i32) {
	// 1 は末尾を表し、既にそこにある。
	if cursor == 1 {
		return;
	}

	let Some(state) = editor.state() else {
		return;
	};
	let caret = snap(&state.text, cursor_offset(start, length, cursor));

	editor.set_selection(caret..caret);
}

/// newCursorPosition を位置に直す。正なら末尾の1つ前、それ以外は先頭から数える。
fn cursor_offset(start: usize, length: usize, cursor: i32) -> i64 {
	let base = if cursor > 0 {
		(start + length) as i64 - 1
	} else {
		start as i64
	};

	base + i64::from(cursor)
}

/// 逆向きや範囲外の指定を、文書の中の範囲に直す。
fn ordered(text: &str, start: i32, end: i32) -> Range<usize> {
	let (start, end) = (start.min(end), start.max(end));

	snap(text, start.into())..snap(text, end.into())
}

/// UTF-16 での長さを返す。
fn utf16_len(text: &str) -> usize {
	text.encode_utf16().count()
}

/// 文書の中の位置に直す。絵文字などの途中なら、その文字の前に寄せる。
fn snap(text: &str, position: i64) -> usize {
	let mut offset = 0;

	for character in text.chars() {
		let next = offset + character.len_utf16();

		if next as i64 > position {
			break;
		}

		offset = next;
	}

	offset
}

/// `from` から前へ `count` だけ戻った位置を返す。文字の途中なら、その文字も含める。
fn back(text: &str, from: usize, count: i32, code_points: bool) -> usize {
	let count = usize::try_from(count).unwrap_or(0);

	if !code_points {
		return snap(text, from.saturating_sub(count) as i64);
	}

	let units: Vec<u16> = text.encode_utf16().take(from).collect();
	let removed: usize = char::decode_utf16(units)
		.map(|c| c.map_or(1, char::len_utf16))
		.collect::<Vec<_>>()
		.iter()
		.rev()
		.take(count)
		.sum();

	from - removed
}

/// `from` から後ろへ `count` だけ進んだ位置を返す。文字の途中なら、その文字も含める。
fn forward(text: &str, from: usize, count: i32, code_points: bool) -> usize {
	let count = usize::try_from(count).unwrap_or(0);
	let mut offset = 0;
	let mut passed = 0;

	for character in text.chars() {
		let enough = if code_points {
			passed >= count
		} else {
			offset >= from.saturating_add(count)
		};

		if offset >= from {
			if enough {
				break;
			}

			passed += 1;
		}

		offset += character.len_utf16();
	}

	offset.max(from)
}
