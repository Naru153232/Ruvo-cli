//! 入力欄の変更の履歴。元に戻す、やり直す単位を決める。
//!
//! 文字全体の控えは持たず、変わった部分だけを覚える。続けて打った文字、続けて消した文字、
//! 1回の変換は、それぞれ1つの単位にまとめる。

use std::collections::VecDeque;
use std::ops::Range;

/// 覚えておく変更の数。
const MAX_CHANGES: usize = 200;
/// 覚えておく文字の合計のバイト数。超えたら古いものから忘れるが、最後の1つは残す。
const MAX_BYTES: usize = 1 << 20;

/// 選択を始めた位置と、キャレットの位置。
pub type Selection = (usize, usize);

/// 1か所の置き換え。
#[derive(Debug, Clone, PartialEq)]
struct Change {
	at: usize,
	removed: String,
	inserted: String,
	before: Selection,
	after: Selection,
}

/// 直前の変更に、次の変更をまとめられるか。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Group {
	#[default]
	Closed,
	/// 続けて打つか、消している。
	Typing,
	/// 変換している。
	Composing,
}

/// 変更の履歴。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
	undo: VecDeque<Change>,
	redo: Vec<Change>,
	group: Group,
	/// 最後の変更をアプリに知らせている間か。
	reporting: bool,
}

impl Change {
	/// 置き換えた後の文字の範囲を返す。
	fn inserted_range(&self) -> Range<usize> {
		self.at..self.at + self.inserted.len()
	}

	/// 置き換えを取り消す。
	fn revert(&self, text: &mut String) {
		text.replace_range(self.inserted_range(), &self.removed);
	}

	/// 置き換えをやり直す。
	fn apply(&self, text: &mut String) {
		text.replace_range(self.at..self.at + self.removed.len(), &self.inserted);
	}

	/// 覚えている文字のバイト数を返す。
	fn bytes(&self) -> usize {
		self.removed.len() + self.inserted.len()
	}

	/// 続けて打つか消した変更なら、まとめて `true` を返す。
	fn merge(&mut self, next: &Change) -> bool {
		if next.removed.is_empty() {
			// 単語の始まりで区切る。
			let starts_word = self.inserted.ends_with(char::is_whitespace)
				&& !next.inserted.starts_with(char::is_whitespace);
			let follows = !self.inserted.is_empty() && self.inserted_range().end == next.at;

			if !follows || starts_word || next.inserted.contains('\n') {
				return false;
			}

			self.inserted.push_str(&next.inserted);
		} else if next.inserted.is_empty() && self.inserted.is_empty() {
			if next.at + next.removed.len() == self.at {
				self.removed.insert_str(0, &next.removed);
			} else if next.at == self.at {
				self.removed.push_str(&next.removed);
			} else {
				return false;
			}

			self.at = next.at;
		} else {
			return false;
		}

		self.after = next.after;
		true
	}
}

impl History {
	/// `text` の `range` を `inserted` に置き換える直前に呼ぶ。`composing` は変換中の文字か。
	pub fn record(
		&mut self,
		text: &str,
		range: Range<usize>,
		inserted: &str,
		before: Selection,
		composing: bool,
	) {
		let changes = &text[range.clone()] != inserted;

		// 入力メソッドは、空の文字を送ることがある。変換の始まりと終わりは記録に使う。
		if !changes && !composing && self.group != Group::Composing {
			return;
		}

		let caret = range.start + inserted.len();
		let next = Change {
			at: range.start,
			removed: text[range.clone()].to_owned(),
			inserted: inserted.to_owned(),
			before,
			after: (caret, caret),
		};

		let group = std::mem::replace(
			&mut self.group,
			match composing {
				true => Group::Composing,
				false => Group::Typing,
			},
		);

		if group == Group::Composing && !composing {
			// 確定した後の文字は、次の単位にする。
			self.group = Group::Closed;
		}

		self.reporting = true;
		self.redo.clear();

		let last = self.undo.back_mut();
		let merged = last.is_some_and(|last| match group {
			Group::Composing if last.inserted_range() == range => {
				inserted.clone_into(&mut last.inserted);
				last.after = next.after;
				true
			}
			Group::Typing if !composing => last.merge(&next),
			_ => false,
		});

		if !merged {
			self.undo.push_back(next);
		}

		self.drop_empty();
		self.trim();
	}

	/// 何も変えていない変更を取り除く。変換を取り消したときに残る。
	fn drop_empty(&mut self) {
		if (self.undo.back()).is_some_and(|change| change.removed == change.inserted)
			&& self.group != Group::Composing
		{
			self.undo.pop_back();
			self.group = Group::Closed;
		}
	}

	/// 上限を超えた分を、古いものから忘れる。
	fn trim(&mut self) {
		let mut bytes: usize = self.undo.iter().map(Change::bytes).sum();

		while self.undo.len() > 1 && (self.undo.len() > MAX_CHANGES || bytes > MAX_BYTES) {
			bytes -= self.undo.pop_front().map_or(0, |change| change.bytes());
		}
	}

	/// 次の変更を、前の変更とまとめないようにする。
	pub fn close(&mut self) {
		self.group = Group::Closed;
		self.drop_empty();
	}

	/// 変更をアプリに知らせ終えたことを伝える。
	pub fn reported(&mut self) {
		self.reporting = false;
	}

	/// アプリが文字を `old` から `new` に変えたことを伝える。入力を受けて直したのなら、その入力の
	/// 一部とみなす。それ以外の変更では、前の履歴が合わなくなるので忘れる。
	pub fn replaced_by_app(&mut self, old: &str, new: &str, after: Selection) {
		let last = self.undo.pop_back().filter(|_| self.reporting);

		self.group = Group::Closed;

		let Some(last) = last else {
			self.forget();
			return;
		};

		let mut base = old.to_owned();

		last.revert(&mut base);

		if let Some((range, inserted)) = difference(&base, new) {
			self.undo.push_back(Change {
				at: range.start,
				removed: base[range].to_owned(),
				inserted: inserted.to_owned(),
				before: last.before,
				after,
			});
			self.trim();
		}
	}

	/// 履歴を忘れる。
	pub fn forget(&mut self) {
		*self = Self::default();
	}

	/// 元に戻せるかを返す。
	pub fn can_undo(&self) -> bool {
		!self.undo.is_empty()
	}

	/// やり直せるかを返す。
	pub fn can_redo(&self) -> bool {
		!self.redo.is_empty()
	}

	/// 1つ元に戻し、そのときの選択範囲を返す。
	pub fn undo(&mut self, text: &mut String) -> Option<Selection> {
		self.close();
		self.reporting = false;
		let change = self.undo.pop_back()?;

		change.revert(text);
		let selection = change.before;

		self.redo.push(change);

		Some(selection)
	}

	/// 1つやり直し、そのときの選択範囲を返す。
	pub fn redo(&mut self, text: &mut String) -> Option<Selection> {
		self.close();
		self.reporting = false;
		let change = self.redo.pop()?;

		change.apply(text);
		let selection = change.after;

		self.undo.push_back(change);

		Some(selection)
	}
}

/// 前後の共通部分を除いた、変わった範囲と新しい文字を返す。同じなら `None`。
fn difference<'a>(old: &str, new: &'a str) -> Option<(Range<usize>, &'a str)> {
	if old == new {
		return None;
	}

	let same = |(a, b): &(char, char)| a == b;
	let length = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
		pairs.map(|(character, _)| character.len_utf8()).sum()
	};

	let start = length(&mut old.chars().zip(new.chars()).take_while(same));
	let (old_rest, new_rest) = (&old[start..], &new[start..]);
	let end = length(
		&mut old_rest
			.chars()
			.rev()
			.zip(new_rest.chars().rev())
			.take_while(same),
	);

	Some((start..old.len() - end, &new_rest[..new_rest.len() - end]))
}

#[cfg(test)]
mod tests {
	use crate::edit::{EditCommand, Editor, Motion};

	/// 1文字ずつ打つ。
	fn type_text(editor: &mut Editor, text: &str) {
		for character in text.chars() {
			editor.replace(None, character.encode_utf8(&mut [0; 4]));
		}
	}

	/// 戻せなくなるまで戻し、途中の文字を順に返す。
	fn undo_all(editor: &mut Editor) -> Vec<String> {
		std::iter::from_fn(|| {
			editor
				.run(EditCommand::Undo)
				.then(|| editor.text().to_owned())
		})
		.collect()
	}

	/// 単語ごとに戻り、同じ順でやり直せることを確認する。
	#[test]
	fn typing_is_undone_by_words() {
		let mut editor = Editor::default();

		type_text(&mut editor, "one two  三");
		assert_eq!(undo_all(&mut editor), ["one two  ", "one ", ""]);
		assert!(editor.run(EditCommand::Redo) && editor.run(EditCommand::Redo));
		assert_eq!((editor.text(), editor.caret()), ("one two  ", 9));

		// 新しく打つと、やり直しは消える。
		type_text(&mut editor, "x");
		assert!(!editor.can_redo() && !editor.run(EditCommand::Redo));
		assert_eq!(editor.text(), "one two  x");
	}

	/// 続けて消した文字と、選択を置き換えた文字が、元の選択範囲と一緒に戻ることを確認する。
	#[test]
	fn deletions_restore_the_selection() {
		let mut editor = Editor::default();

		type_text(&mut editor, "a日😀b");
		editor.run(EditCommand::Backspace);
		editor.run(EditCommand::Backspace);
		assert_eq!(editor.text(), "a日");
		editor.run(EditCommand::Undo);
		assert_eq!((editor.text(), editor.caret()), ("a日😀b", 9));

		editor.select(1, 8);
		type_text(&mut editor, "xy");
		assert_eq!(editor.text(), "axyb");
		editor.run(EditCommand::Undo);
		assert_eq!((editor.text(), editor.selection()), ("a日😀b", 1..8));

		editor.select(0, 0);
		editor.run(EditCommand::Delete);
		editor.run(EditCommand::Delete);
		editor.run(EditCommand::Undo);
		assert_eq!((editor.text(), editor.caret()), ("a日😀b", 0));
	}

	/// 変換の途中の文字は残らず、1回の変換が1つの単位になることを確認する。
	#[test]
	fn a_composition_is_one_step() {
		let mut editor = Editor::default();

		type_text(&mut editor, "a");

		for text in ["に", "にほ", "日本"] {
			editor.compose(text, text.len()..text.len());
		}

		editor.replace(None, "日本");
		editor.compose("ご", 3..3);
		editor.compose("語", 3..3);
		editor.finish_composing();
		type_text(&mut editor, "!");
		assert_eq!(undo_all(&mut editor), ["a日本語", "a日本", "a", ""]);

		// 取り消した変換は残らない。
		editor.compose("x", 1..1);
		editor.compose("", 0..0);
		assert!(!editor.can_undo());

		// 変換中に戻すと、その変換だけが消える。
		type_text(&mut editor, "a");
		editor.compose("に", 3..3);
		editor.run(EditCommand::Undo);
		assert_eq!((editor.text(), editor.composing()), ("a", None));
	}

	/// キャレットを動かすか、範囲を指定した編集で、単位が分かれることを確認する。
	#[test]
	fn moving_the_caret_starts_a_new_step() {
		let mut editor = Editor::default();

		type_text(&mut editor, "ab");

		// 同じ位置を選び直しても、ホストが入力のたびに行うことがあるので分けない。
		editor.select(2, 2);
		type_text(&mut editor, "c");
		let to = Motion::Left;

		editor.run(EditCommand::Move { to, extend: false });
		type_text(&mut editor, "x");
		assert_eq!(undo_all(&mut editor), ["abc", ""]);
	}

	/// 入力を受けてアプリが直した文字は入力の一部になり、ほかの変更では履歴を忘れることを確認する。
	#[test]
	fn app_changes_keep_the_history_consistent() {
		let mut editor = Editor::default();

		type_text(&mut editor, "12 ");
		editor.reported();
		type_text(&mut editor, "34");
		editor.set_text("12-34");
		editor.reported();
		assert_eq!(undo_all(&mut editor), ["12 ", ""]);
		editor.run(EditCommand::Redo);
		editor.run(EditCommand::Redo);
		assert_eq!((editor.text(), editor.caret()), ("12-34", 5));

		// アプリが断った文字は、履歴に残らない。
		type_text(&mut editor, "x");
		editor.set_text("12-34");
		editor.reported();
		editor.run(EditCommand::Undo);
		assert_eq!(editor.text(), "12 ");
		editor.set_text("別の文書");
		assert!(!editor.can_undo() && !editor.can_redo());
	}

	/// 何も変えない入力では、やり直しを失わないことを確認する。
	#[test]
	fn empty_edits_keep_redo() {
		let mut editor = Editor::default();

		type_text(&mut editor, "one two");
		editor.run(EditCommand::Undo);
		editor.compose("", 0..0);
		editor.replace(None, "");
		editor.replace(Some(0..3), "one");
		assert!(editor.run(EditCommand::Redo));
		assert_eq!(editor.text(), "one two");
	}

	/// 履歴の数と大きさに上限があることを確認する。
	#[test]
	fn the_history_is_bounded() {
		let mut editor = Editor::default();

		type_text(&mut editor, &"a ".repeat(300));
		assert_eq!(undo_all(&mut editor).len(), super::MAX_CHANGES);
		let mut editor = Editor::default();

		for _ in 0..4 {
			editor.paste(&"x".repeat(super::MAX_BYTES / 2));
		}

		assert_eq!(undo_all(&mut editor).len(), 2);
	}
}
