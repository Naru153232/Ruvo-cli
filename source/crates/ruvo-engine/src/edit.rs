//! 入力欄の文字、選択範囲、変換中の範囲。画面やOSには触れない。
//!
//! 中ではUTF-8のバイト数で位置を持ち、ホストとはUTF-16の単位でやり取りする。

use std::ops::Range;

use ruvo_platform::{Paragraph, Span, TextPosition};
use unicode_segmentation::UnicodeSegmentation;

use crate::css::style::Style;
use crate::history::History;

/// 1つの入力欄。
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Editor {
	text: String,
	/// 選択を始めた位置と、キャレットの位置。
	anchor: usize,
	caret: usize,
	composing: Option<Range<usize>>,
	history: History,
	/// 改行と折り返しのある欄か。
	multiline: bool,
	/// 利用者が文字を変えられない欄か。選択とコピーはできる。
	pub read_only: bool,
	/// 利用者が入力できる長さの上限。UTF-16の単位で数える。
	pub max_length: Option<usize>,
	/// 文字を並べる幅。配置のときに決まる。
	pub width: f32,
	/// 折り返した行の中での、キャレットの置き方。
	place: Place,
	/// はみ出した文字を左へずらした長さ。
	pub scroll: f32,
}

/// ホストが読む入力欄の状態。位置はUTF-16の単位で表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextInputState {
	pub text: String,
	pub selection: Range<usize>,
	/// 変換中の範囲。
	pub composing: Option<Range<usize>>,
}

/// キーボードなどから行う編集。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditCommand {
	Backspace,
	Delete,
	DeleteWordBackward,
	DeleteToStart,
	/// 移動。`extend` なら選択範囲を広げる。
	Move {
		to: Motion,
		extend: bool,
	},
	SelectAll,
	Copy,
	Cut,
	Paste,
	Undo,
	Redo,
	/// 改行を入れる。1行の欄では何もしない。
	InsertNewline,
}

/// キャレットの行き先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
	Left,
	Right,
	WordLeft,
	WordRight,
	/// 行の先頭。1行の欄では文字の先頭と同じ。
	Start,
	/// 行の末尾。1行の欄では文字の末尾と同じ。
	End,
	/// 上の行。上の行がなければ文字の先頭。
	Up,
	/// 下の行。下の行がなければ文字の末尾。
	Down,
	/// 文字全体の先頭。
	TextStart,
	/// 文字全体の末尾。
	TextEnd,
}

/// 文字の位置だけでは決まらない、キャレットの置き方。文字か位置が変わると初めに戻る。
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Place {
	/// 折り返しや書く向きの変わる位置で、前の文字の側に置くか。
	line_end: bool,
	/// 上下に続けて動くときに保つ、横の位置。
	column: Option<f32>,
}

/// 1つの書式の段落を作る。
pub fn paragraph(text: &str, style: &Style, wrap: bool) -> Paragraph {
	Paragraph {
		spans: vec![Span {
			text: text.to_owned(),
			style: style.text.scaled_font(),
		}],
		align: style.text.align,
		rtl: style.text.rtl,
		wrap,
		ellipsis: false,
		max_lines: None,
		tabs: style.text.tabs(),
		boxes: Vec::new(),
	}
}

/// 右から左へ書く文字か、その向きを指定する制御文字があるかを返す。
pub fn has_right_to_left(text: &str) -> bool {
	text.chars().any(|character| {
		matches!(
			character,
			'\u{0590}'..='\u{08ff}'
				| '\u{200f}'
				| '\u{202b}'
				| '\u{202e}'
				| '\u{2067}'
				| '\u{fb1d}'..='\u{fdff}'
				| '\u{fe70}'..='\u{fefc}'
				| '\u{10800}'..='\u{10fff}'
				| '\u{1e800}'..='\u{1efff}'
		)
	})
}

/// 位置の前後にある単語の範囲を返す。文字がなければ `None`。
pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
	text.split_word_bound_indices()
		.map(|(start, word)| start..start + word.len())
		.find(|word| word.contains(&offset) || word.end == text.len())
}

impl Editor {
	/// 改行と折り返しのある欄を作る。
	pub fn multiline() -> Self {
		Self {
			multiline: true,
			..Self::default()
		}
	}

	/// 改行と折り返しのある欄かを返す。
	pub fn is_multiline(&self) -> bool {
		self.multiline
	}

	/// 配置に使う段落と、並べる幅を返す。1行の欄でも、右から左へ書く文字を右に寄せるために幅を使う。
	/// `shown` は画面に出す文字。
	pub fn paragraph(&self, shown: &str, style: &Style) -> (Paragraph, Option<f32>) {
		(paragraph(shown, style, self.multiline), Some(self.width))
	}

	/// 折り返しや書く向きの変わる位置で、キャレットを前の文字の側に置くかを返す。
	pub fn at_line_end(&self) -> bool {
		self.place.line_end
	}

	/// 上下に続けて動いているときの、横の位置を返す。
	pub fn column(&self) -> Option<f32> {
		self.place.column
	}

	/// 配置から求めた位置へキャレットを動かす。`column` は、上下に動くときに保つ横の位置。
	pub fn move_to(&mut self, position: TextPosition, extend: bool, column: Option<f32>) {
		let caret = position.offset;

		self.select(if extend { self.anchor } else { caret }, caret);

		self.place = Place {
			line_end: position.line_end,
			column,
		};
	}

	/// 文字を返す。
	pub fn text(&self) -> &str {
		&self.text
	}

	/// 選択範囲を昇順で返す。
	pub fn selection(&self) -> Range<usize> {
		self.anchor.min(self.caret)..self.anchor.max(self.caret)
	}

	/// 変換中の範囲を返す。
	pub fn composing(&self) -> Option<Range<usize>> {
		self.composing.clone()
	}

	/// キャレットの位置を返す。
	pub fn caret(&self) -> usize {
		self.caret
	}

	/// 文字を置き換える。同じなら、変換中の範囲と選択範囲を保つ。
	pub fn set_text(&mut self, text: &str) {
		if self.text == text {
			return;
		}

		let at_end = self.caret == self.text.len();
		let old = std::mem::replace(&mut self.text, text.to_owned());

		self.composing = None;
		let caret = if at_end { text.len() } else { self.caret };

		self.caret = self.boundary(caret);
		self.anchor = self.caret;
		self.place = Place::default();
		self.history
			.replaced_by_app(&old, text, (self.anchor, self.caret));
	}

	/// 直前の編集をアプリに知らせ終えたことを伝える。この後のアプリの変更は、編集とは別に扱う。
	pub fn reported(&mut self) {
		self.history.reported();
	}

	/// 履歴を忘れる。隠す文字を残さないために使う。
	pub fn forget_history(&mut self) {
		self.history.forget();
	}

	/// 元に戻せるかを返す。
	pub fn can_undo(&self) -> bool {
		self.history.can_undo()
	}

	/// やり直せるかを返す。
	pub fn can_redo(&self) -> bool {
		self.history.can_redo()
	}

	/// 文字の途中を指さないように、位置を前へずらす。
	fn boundary(&self, mut offset: usize) -> usize {
		offset = offset.min(self.text.len());

		while !self.text.is_char_boundary(offset) {
			offset -= 1;
		}

		offset
	}

	/// 範囲を選ぶ。`caret` が動く側。
	pub fn select(&mut self, anchor: usize, caret: usize) {
		let new = (self.boundary(anchor), self.boundary(caret));

		if new != (self.anchor, self.caret) {
			(self.anchor, self.caret) = new;
			self.place = Place::default();

			// 変換中は、変換が終わるまでを1つの単位にする。
			if self.composing.is_none() {
				self.history.close();
			}
		}
	}

	/// 範囲を `text` に置き換え、その末尾にキャレットを置く。範囲がなければ、変換中か選択中の
	/// 文字を置き換える。
	pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
		self.replace_with(range, text, false);
	}

	/// 選択範囲を、ほかの入力とまとめずに置き換える。
	pub fn paste(&mut self, text: &str) {
		self.finish_composing();
		self.history.close();
		self.replace(None, text);
		self.history.close();
	}

	/// 範囲を置き換え、履歴に残す。`composing` は、続きのある変換の文字か。
	fn replace_with(&mut self, range: Option<Range<usize>>, text: &str, composing: bool) {
		if self.read_only {
			return;
		}

		let range = range
			.or(self.composing.take())
			.unwrap_or_else(|| self.selection());
		let range = self.boundary(range.start)..self.boundary(range.end.max(range.start));
		let text = match self.multiline {
			true => text.replace("\r\n", "\n").replace('\r', "\n"),
			// 1行の欄には改行を入れない。
			false => text.replace(['\n', '\r'], " "),
		};
		// 変換中の文字は、確定するときに上限へ収める。
		let text = match composing {
			true => &text[..],
			false => self.fitting(&text, &range),
		};

		let before = (self.anchor, self.caret);

		self.history
			.record(&self.text, range.clone(), text, before, composing);
		self.text.replace_range(range.clone(), text);
		self.composing = None;
		self.place = Place::default();
		self.caret = range.start + text.len();
		self.anchor = self.caret;
	}

	/// `range` を置き換えても上限を超えないように、`text` の後ろを切り詰める。
	fn fitting<'a>(&self, text: &'a str, range: &Range<usize>) -> &'a str {
		let Some(max) = self.max_length else {
			return text;
		};
		let length = |part: &str| part.encode_utf16().count();
		let kept = length(&self.text) - length(&self.text[range.clone()]);
		let mut room = max.saturating_sub(kept);
		let mut end = 0;

		// 絵文字などの、見た目の1文字の途中では切らない。
		for grapheme in text.graphemes(true) {
			let size = length(grapheme);

			if size > room {
				break;
			}

			room -= size;
			end += grapheme.len();
		}

		&text[..end]
	}

	/// 変換中の文字を置き換える。`selection` は、その文字の先頭から数える。空なら取り消す。
	pub fn compose(&mut self, text: &str, selection: Range<usize>) {
		if self.read_only {
			return;
		}

		let start = self
			.composing
			.clone()
			.unwrap_or_else(|| self.selection())
			.start;

		self.replace_with(None, text, !text.is_empty());

		if !text.is_empty() {
			self.composing = Some(start..start + text.len());
			self.select(start + selection.start, start + selection.end);
		}
	}

	/// 変換中の文字を、そのまま確定する。
	pub fn finish_composing(&mut self) {
		if let Some(range) = self.composing.take() {
			let range = self.boundary(range.start)..self.boundary(range.end);
			let composed = self.text[range.clone()].to_owned();
			let fitting = self.fitting(&composed, &range).len();

			if fitting < composed.len() {
				self.replace(Some(range.start + fitting..range.end), "");
			}

			self.history.close();
		}
	}

	/// 移動か削除を行う。文字が変わったかを返す。クリップボードを使う命令は何もしない。
	pub fn run(&mut self, command: EditCommand) -> bool {
		let target = match command {
			EditCommand::Backspace => Motion::Left,
			EditCommand::Delete => Motion::Right,
			EditCommand::DeleteWordBackward => Motion::WordLeft,
			EditCommand::DeleteToStart => Motion::Start,
			EditCommand::Move { to, extend } => {
				let selection = self.selection();
				let caret = match to {
					Motion::Left if !extend && !selection.is_empty() => selection.start,
					Motion::Right if !extend && !selection.is_empty() => selection.end,
					_ => self.target(to),
				};

				self.select(if extend { self.anchor } else { caret }, caret);
				return false;
			}
			EditCommand::InsertNewline if self.multiline => {
				self.replace(None, "\n");
				return true;
			}
			EditCommand::SelectAll => {
				self.select(0, self.text.len());
				return false;
			}
			EditCommand::Undo | EditCommand::Redo if !self.read_only => {
				self.finish_composing();
				let selection = match command {
					EditCommand::Undo => self.history.undo(&mut self.text),
					_ => self.history.redo(&mut self.text),
				};

				if let Some(selection) = selection {
					(self.anchor, self.caret) = selection;
					self.place = Place::default();
				}

				return selection.is_some();
			}
			_ => return false,
		};

		let mut range = self.selection();

		if range.is_empty() {
			let end = self.target(target);

			range = end.min(self.caret)..end.max(self.caret);
		}

		if range.is_empty() {
			return false;
		}

		self.replace(Some(range), "");
		true
	}

	/// 配置を使わずに、移動した先の位置を返す。行ごとの移動と、右から左へ書く文字の移動は
	/// [`crate::lines`] が扱う。
	fn target(&self, motion: Motion) -> usize {
		let (before, after) = self.text.split_at(self.caret);
		let len = self.text.len();
		let is_word = |(_, word): &(usize, &str)| !word.trim().is_empty();

		match motion {
			Motion::Left => {
				let last = before.grapheme_indices(true).next_back();

				last.map_or(0, |(index, _)| index)
			}
			Motion::Right => {
				let next = after.graphemes(true).next();

				self.caret + next.map_or(0, str::len)
			}
			Motion::WordLeft => {
				let word = before.split_word_bound_indices().rev().find(is_word);

				word.map_or(0, |(index, _)| index)
			}
			Motion::WordRight => {
				let word = after.split_word_bound_indices().find(is_word);

				word.map_or(len, |(index, word)| self.caret + index + word.len())
			}
			Motion::Start | Motion::Up | Motion::TextStart => 0,
			Motion::End | Motion::Down | Motion::TextEnd => len,
		}
	}

	/// 位置の前後にある単語を選ぶ。
	pub fn select_word(&mut self, offset: usize) {
		if let Some(word) = word_at(&self.text, offset) {
			self.select(word.start, word.end);
		}
	}

	/// ホストに見せる状態を返す。
	pub fn state(&self) -> TextInputState {
		TextInputState {
			text: self.text.clone(),
			selection: self.to_utf16(self.selection()),
			composing: self.composing.clone().map(|range| self.to_utf16(range)),
		}
	}

	/// UTF-8の範囲をUTF-16にする。
	pub fn to_utf16(&self, range: Range<usize>) -> Range<usize> {
		let convert = |offset| self.text[..offset].encode_utf16().count();

		convert(range.start)..convert(range.end)
	}

	/// UTF-16の範囲をUTF-8にする。
	pub fn to_utf8(&self, range: Range<usize>) -> Range<usize> {
		utf8_offset(&self.text, range.start)..utf8_offset(&self.text, range.end)
	}
}

/// UTF-16の位置をUTF-8の位置にする。文字の途中なら、その文字の前を返す。
pub fn utf8_offset(text: &str, utf16: usize) -> usize {
	let mut units = 0;

	for (index, character) in text.char_indices() {
		units += character.len_utf16();

		if units > utf16 {
			return index;
		}
	}

	text.len()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 空欄の案内、入力済みの文字、キャレットの配置に同じ幅と行揃えを使う。
	#[test]
	fn input_respects_alignment() {
		let mut style = Style::default();
		let editor = Editor {
			width: 120.0,
			..Editor::default()
		};

		style.text.align = ruvo_platform::TextAlign::End;

		for shown in ["", "名前"] {
			let (paragraph, width) = editor.paragraph(shown, &style);

			assert_eq!(paragraph.align, ruvo_platform::TextAlign::End);
			assert_eq!(width, Some(120.0));
		}
	}

	/// 変換の途中の置き換え、確定、取り消しを確認する。
	#[test]
	fn composition_is_replaced_and_committed() {
		let mut editor = Editor::default();

		editor.set_text("ab");
		editor.select(1, 1);
		editor.compose("に", 3..3);
		editor.compose("日本", 0..3);
		assert_eq!(editor.text(), "a日本b");
		assert_eq!(editor.selection(), 1..4);
		assert_eq!(editor.state().composing, Some(1..3));
		editor.replace(None, "日本");
		assert_eq!((editor.text(), editor.caret()), ("a日本b", 7));
		editor.compose("x", 1..1);
		editor.compose("", 0..0);
		assert_eq!((editor.text(), editor.composing()), ("a日本b", None));
	}

	/// 絵文字の結合や単語の単位で動くことを確認する。
	#[test]
	fn editing_moves_by_visible_characters() {
		let mut editor = Editor::default();

		editor.set_text("hi 👨‍👩‍👧");
		assert!(editor.run(EditCommand::Backspace));
		assert_eq!(editor.text(), "hi ");
		assert!(editor.run(EditCommand::DeleteWordBackward));
		assert_eq!(editor.text(), "");
		assert!(!editor.run(EditCommand::Backspace));
	}

	/// サロゲートペアを含む文字列で、UTF-16の位置を変換できることを確認する。
	#[test]
	fn read_only_editor_keeps_its_text_but_can_select() {
		let mut editor = Editor::default();

		editor.set_text("abc");
		editor.read_only = true;
		editor.paste("x");
		editor.compose("に", 3..3);
		assert!(editor.run(EditCommand::Backspace));
		editor.run(EditCommand::SelectAll);

		assert_eq!(editor.text(), "abc");
		assert_eq!(editor.selection(), 0..3);
		assert!(editor.composing().is_none());
	}

	#[test]
	fn max_length_counts_utf16_and_keeps_graphemes_whole() {
		let mut editor = Editor {
			max_length: Some(3),
			..Editor::default()
		};

		editor.paste("ab😀");
		assert_eq!(editor.text(), "ab");

		// 変換中は超えてもよく、確定で切り詰める。
		editor.compose("日本", 6..6);
		assert_eq!(editor.text(), "ab日本");
		editor.finish_composing();
		assert_eq!(editor.text(), "ab日");

		// アプリが入れた長い文字は残し、削除はできる。
		editor.set_text("abcdef");
		assert!(editor.run(EditCommand::Backspace));
		assert_eq!(editor.text(), "abcde");
	}

	#[test]
	fn utf16_offsets_round_trip() {
		let mut editor = Editor::default();

		editor.set_text("a😀b");
		assert_eq!(editor.to_utf8(1..3), 1..5);
		assert_eq!(editor.to_utf16(1..5), 1..3);
		assert_eq!(utf8_offset("a😀b", 2), 1);
	}
}
