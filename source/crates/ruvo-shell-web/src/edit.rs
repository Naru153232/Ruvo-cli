//! ブラウザの input 要素で行われた編集を、Engine への操作に直す。
//!
//! ブラウザは編集後の値だけを教える。値の全体を毎回置き換えると、Engine の選択範囲や
//! 変換中の状態が失われるので、変わった部分だけを操作にする。位置は UTF-16 で数える。

use std::ops::Range;

/// Engine が今持っている編集の状態。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditState {
	pub text: String,
	pub selection: Range<usize>,
	/// キャレットが選択範囲の始まりにあるか。Shift と左矢印で広げたときなど。
	/// Engine の状態には向きが含まれないので、ブラウザから受けたときだけ使う。
	pub is_backward: bool,
	/// 変換中の範囲。
	pub composing: Option<Range<usize>>,
}

/// Engine に行う操作。書かれた順に適用する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditStep {
	/// 変換中の文字列を確定する。
	FinishComposing,
	/// 範囲を文字列に置き換える。
	Replace(Range<usize>, String),
	/// 選択範囲を変える。範囲の終わりをキャレットとし、逆向きなら終わりのほうが小さい。
	Select(Range<usize>),
	/// 変換中の範囲、なければ選択範囲を、変換中の文字列にする。選択は文字列の中の位置。
	Compose(String, Range<usize>),
}

/// ブラウザの状態 `next` に Engine の状態 `current` を合わせる操作を求める。
pub fn plan_edit(current: &EditState, next: &EditState) -> Vec<EditStep> {
	if current == next {
		return Vec::new();
	}

	let old: Vec<u16> = current.text.encode_utf16().collect();
	let new: Vec<u16> = next.text.encode_utf16().collect();
	let next_composing = next
		.composing
		.clone()
		.filter(|range| range.end <= new.len());

	if let Some(composing) = next_composing
		&& let Some(steps) = plan_composing(current, next, &old, &new, composing)
	{
		return steps;
	}

	let mut steps = Vec::new();

	if current.composing.is_some() {
		steps.push(EditStep::FinishComposing);
	}

	if let Some((range, inserted)) = difference(&old, &new) {
		steps.push(EditStep::Replace(range, inserted));
	}

	let Range { start, end } = next.selection;

	steps.push(EditStep::Select(if next.is_backward {
		end..start
	} else {
		start..end
	}));
	steps
}

/// 変換中の操作を求める。変換中でない部分も変わっていれば `None`。
fn plan_composing(
	current: &EditState,
	next: &EditState,
	old: &[u16],
	new: &[u16],
	composing: Range<usize>,
) -> Option<Vec<EditStep>> {
	let suffix = &new[composing.end..];
	let replaced = composing.start..old.len().checked_sub(suffix.len())?;
	let is_same_outside = replaced.start <= replaced.end
		&& old[..replaced.start] == new[..composing.start]
		&& old[replaced.end..] == *suffix;

	if !is_same_outside {
		return None;
	}

	let mut steps = Vec::new();
	let target = current.composing.as_ref().unwrap_or(&current.selection);

	if *target != replaced {
		if current.composing.is_some() {
			steps.push(EditStep::FinishComposing);
		}

		steps.push(EditStep::Select(replaced));
	}

	let length = composing.len();
	let within = |position: usize| position.saturating_sub(composing.start).min(length);
	let selection = within(next.selection.start)..within(next.selection.end);
	let text = String::from_utf16_lossy(&new[composing]);

	steps.push(EditStep::Compose(text, selection));
	Some(steps)
}

/// 前後の共通部分を除いた、置き換える範囲と新しい文字列を求める。
fn difference(old: &[u16], new: &[u16]) -> Option<(Range<usize>, String)> {
	let shorter = old.len().min(new.len());
	let mut prefix = (0..shorter).take_while(|&i| old[i] == new[i]).count();

	if prefix > 0 && is_high_surrogate(old[prefix - 1]) {
		prefix -= 1;
	}

	let (old_len, new_len) = (old.len(), new.len());
	let mut suffix = (0..shorter - prefix)
		.take_while(|&i| old[old_len - 1 - i] == new[new_len - 1 - i])
		.count();

	if suffix > 0 && is_low_surrogate(old[old_len - suffix]) {
		suffix -= 1;
	}

	if prefix == old_len && prefix == new_len {
		return None;
	}

	let inserted = String::from_utf16_lossy(&new[prefix..new_len - suffix]);

	Some((prefix..old_len - suffix, inserted))
}

/// 2単位で表す文字の前半かを返す。
fn is_high_surrogate(unit: u16) -> bool {
	(0xD800..0xDC00).contains(&unit)
}

/// 2単位で表す文字の後半かを返す。
fn is_low_surrogate(unit: u16) -> bool {
	(0xDC00..0xE000).contains(&unit)
}
