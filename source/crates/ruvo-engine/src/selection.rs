//! 表示した文字(`text`)の選択とコピー。入力欄の中の選択は `edit.rs` が持つ。

use std::collections::HashMap;
use std::ops::Range;

use ruvo_platform::{
	JsEngine, NodeId, Platform, Point, Rect, TextPosition, TextSelection, TextSystem,
};

use crate::css::style::{Display, UserSelect};
use crate::edit::{EditCommand, word_at};
use crate::engine::Engine;
use crate::hit::{hit_text, screen_rect};
use crate::input::is_disabled;
use crate::layout::Item;
use crate::semantics::{has_role, is_operable};
use crate::text::Run;
use crate::tree::Tree;

/// 段落を持つ要素と、その中での段落の番号。
pub type RunKey = (NodeId, usize);

/// 表示した文字の中の位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPoint {
	pub run: RunKey,
	/// 段落の先頭からの、UTF-8での位置。
	pub offset: usize,
}

/// 選択範囲の片方の端。
#[derive(Debug, Clone)]
struct End {
	at: TextPoint,
	/// 段落の先頭から端までの文字。アプリが書き換えたことを見分ける。
	before: String,
}

/// 表示した文字の選択範囲。端は書かれた順と逆でもよい。
#[derive(Debug, Clone)]
pub struct Selection {
	/// 広げても動かない端。
	anchor: End,
	focus: End,
	/// 選び始めた文字の位置。`user-select` の `all` と `contain` の範囲を決める。
	origin: TextPoint,
}

/// ホストのつまみで動かす端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionEnd {
	Start,
	End,
}

/// 1つの段落の中で選ばれている範囲。
struct Part {
	run: RunKey,
	range: Range<usize>,
}

impl End {
	/// 位置から端を作る。段落がなければ `None`。
	fn new(tree: &Tree, at: TextPoint) -> Option<Self> {
		let text = run_at(tree, at.run)?.text();
		let before = text.get(..at.offset)?.to_owned();

		Some(Self { at, before })
	}

	/// 端までの文字が変わらず、いまも選べるかを返す。後ろに文字が増えただけなら選択を残す。
	fn is_valid(&self, tree: &Tree) -> bool {
		let (owner, _) = self.at.run;
		let is_visible = tree
			.path(owner)
			.all(|id| tree.nodes[&id].style.layout.display != Display::None);

		is_visible
			&& tree.is_shown(owner)
			&& run_at(tree, self.at.run).is_some_and(|run| {
				has_selectable(tree, run) && run.text().starts_with(&self.before)
			})
	}
}

impl Selection {
	/// 広げても動かない端の、段落を持つ要素を返す。
	pub fn anchor_owner(&self) -> NodeId {
		self.anchor.at.run.0
	}
}

/// 番号の段落を返す。
fn run_at(tree: &Tree, (owner, index): RunKey) -> Option<&Run> {
	tree.get(owner)?.layout.runs.get(index)
}

/// 要素が、直接持つ文字の選択を許しているかを返す。
fn is_selectable(tree: &Tree, owner: NodeId) -> bool {
	tree.get(owner)
		.is_some_and(|node| node.style.text.select != UserSelect::None && !node.style.text.hidden)
}

/// 段落に、選べる文字があるかを返す。
fn has_selectable(tree: &Tree, run: &Run) -> bool {
	run.sources
		.iter()
		.any(|(source, _)| is_selectable(tree, *source))
}

/// 位置にある文字を書いた要素を返す。
fn source_at(tree: &Tree, at: TextPoint) -> Option<NodeId> {
	run_at(tree, at.run)?.source_at(at.offset)
}

/// 段落の範囲のうち、選べる部分だけを順に返す。
pub fn selectable_parts(tree: &Tree, run: &Run, range: Range<usize>) -> Vec<Range<usize>> {
	let mut parts = Vec::new();
	let mut start = 0;

	for (source, end) in &run.sources {
		let part = range.start.max(start)..range.end.min(*end);

		start = *end;

		if !part.is_empty() && is_selectable(tree, *source) {
			parts.push(part);
		}
	}

	parts
}

/// `at` の文字をまとめて選ぶ、`user-select: all` の最も外側の要素を返す。
fn whole_owner(tree: &Tree, at: TextPoint) -> Option<NodeId> {
	tree.path(source_at(tree, at)?)
		.take_while(|id| tree.nodes[id].style.text.select == UserSelect::All)
		.last()
}

/// `at` から始めた選択を中に留める、最も近い要素を返す。
fn containing_owner(tree: &Tree, at: TextPoint) -> Option<NodeId> {
	tree.path(source_at(tree, at)?)
		.find(|id| tree.nodes[id].style.paint.contains_selection)
}

/// 要素の中の文字の、最初と最後の位置を返す。
fn text_bounds(tree: &Tree, owner: NodeId) -> Option<(TextPoint, TextPoint)> {
	let mut bounds: Option<(TextPoint, TextPoint)> = None;

	for run in text_runs(tree) {
		let mut start = 0;

		for (source, end) in &run_at(tree, run)?.sources {
			let from = TextPoint { run, offset: start };
			let to = TextPoint { run, offset: *end };

			start = *end;

			if tree.path(*source).any(|id| id == owner) {
				bounds = Some((bounds.map_or(from, |(first, _)| first), to));
			}
		}
	}

	bounds
}

/// 書かれた順を比べられる値にする。
fn text_order(tree: &Tree, at: TextPoint) -> (Option<usize>, usize) {
	let index = text_runs(tree).iter().position(|run| *run == at.run);

	(index, at.offset)
}

/// 押した位置から選択を始められるかを返す。ボタンなどの上では、押す操作を優先する。
pub fn can_start_selection(tree: &Tree, at: TextPoint) -> bool {
	let (owner, _) = at.run;

	source_at(tree, at).is_some_and(|source| is_selectable(tree, source))
		&& !is_disabled(tree, owner)
		&& !tree
			.path(owner)
			.any(|id| has_role(&tree.nodes[&id], is_operable))
}

/// 選べる段落を、書かれた順に返す。
fn text_runs(tree: &Tree) -> Vec<RunKey> {
	let mut runs = Vec::new();
	let mut stack: Vec<(NodeId, Item)> = tree
		.root
		.into_iter()
		.map(|root| (root, Item::Node(root)))
		.collect();

	while let Some((owner, item)) = stack.pop() {
		match item {
			Item::Run(index) => {
				let run = run_at(tree, (owner, index));

				if run.is_some_and(|run| has_selectable(tree, run)) {
					runs.push((owner, index));
				}
			}
			Item::Node(id) => {
				let node = tree
					.get(id)
					.filter(|node| node.style.layout.display != Display::None);

				if let Some(items) = node.and_then(|node| node.layout.cache.items.as_ref()) {
					stack.extend(items.iter().rev().map(|item| (id, *item)));
				}
			}
		}
	}

	runs
}

/// 選ばれている範囲を、書かれた順に段落ごとに返す。
fn selected_parts(tree: &Tree) -> Vec<Part> {
	let Some(selection) = &tree.interaction.selection else {
		return Vec::new();
	};
	let (anchor, focus) = (selection.anchor.at, selection.focus.at);

	if anchor.run == focus.run {
		let range = anchor.offset.min(focus.offset)..anchor.offset.max(focus.offset);

		return vec![Part {
			run: anchor.run,
			range,
		}];
	}

	let runs = text_runs(tree);
	let index_of = |point: TextPoint| runs.iter().position(|run| *run == point.run);
	let (Some(from), Some(to)) = (index_of(anchor), index_of(focus)) else {
		return Vec::new();
	};
	let (first, last, start, end) = if from < to {
		(from, to, anchor.offset, focus.offset)
	} else {
		(to, from, focus.offset, anchor.offset)
	};
	let part = |index: usize| {
		let run = runs[index];
		let len = run_at(tree, run).map_or(0, |run| run.text().len());
		let start = if index == first { start } else { 0 };
		let end = if index == last { end } else { len };

		Part {
			run,
			range: start..end,
		}
	};

	(first..=last).map(part).collect()
}

/// 描くときに使う、段落ごとの選択範囲を返す。
pub fn selected_ranges(tree: &Tree) -> HashMap<RunKey, Range<usize>> {
	selected_parts(tree)
		.into_iter()
		.filter(|part| !part.range.is_empty())
		.map(|part| (part.run, part.range))
		.collect()
}

/// 範囲の、`text-transform` で変える前の文字を返す。隠した部分と、選べない部分は含めない。
fn part_text(tree: &Tree, part: &Part) -> String {
	let Some(run) = run_at(tree, part.run) else {
		return String::new();
	};
	selectable_parts(tree, run, part.range.clone())
		.into_iter()
		.filter_map(|range| run.source_text(range))
		.collect()
}

/// 段落の、画面での位置を返す。変形は考えない。
fn run_rect(tree: &Tree, (owner, index): RunKey) -> Option<Rect> {
	let rect = run_at(tree, (owner, index))?.rect;
	let origin = screen_rect(tree, owner);
	let scroll = tree.nodes[&owner].layout.offset();

	Some(rect.offset(origin.x - scroll.x, origin.y - scroll.y))
}

/// 点に最も近い、選べる文字の位置を返す。上下の近さを左右より優先する。
/// `within` があれば、最初から最後までの段落だけを調べる。
fn nearest_text(
	tree: &Tree,
	point: Point,
	within: Option<(TextPoint, TextPoint)>,
) -> Option<TextPoint> {
	let mut best: Option<((f32, f32), RunKey, Rect)> = None;
	let mut runs = text_runs(tree);

	if let Some((first, last)) = within {
		let index = |at: TextPoint| runs.iter().position(|run| *run == at.run);

		runs = runs.get(index(first)?..=index(last)?)?.to_vec();
	}

	for run in runs {
		let Some(rect) = run_rect(tree, run) else {
			continue;
		};
		let distance = (
			(rect.y - point.y).max(point.y - rect.bottom()).max(0.0),
			(rect.x - point.x).max(point.x - rect.right()).max(0.0),
		);

		if best.is_none_or(|(shortest, ..)| distance < shortest) {
			best = Some((distance, run, rect));
		}
	}

	let (_, run, rect) = best?;
	let local = Point {
		x: point.x - rect.x,
		y: point.y - rect.y,
	};
	let offset = run_at(tree, run)?.shown.as_ref()?.offset_at(local);

	Some(TextPoint { run, offset })
}

/// 選択範囲の端に置くキャレットの矩形を、画面の左上を原点として返す。
fn end_rect(tree: &Tree, run: RunKey, position: TextPosition) -> Option<Rect> {
	let origin = run_rect(tree, run)?;
	let caret = run_at(tree, run)?.shown.as_ref()?.caret_at(position);

	Some(caret.offset(origin.x, origin.y))
}

/// ホストに伝える両端の位置を返す。文字を選んでいなければ `None`。
fn selection_area(tree: &Tree) -> Option<TextSelection> {
	let parts = selected_parts(tree);

	if parts.iter().all(|part| part.range.is_empty()) {
		return None;
	}

	let (first, last) = (parts.first()?, parts.last()?);
	let start = TextPosition {
		offset: first.range.start,
		line_end: false,
	};
	let end = TextPosition {
		offset: last.range.end,
		line_end: true,
	};

	Some(TextSelection {
		start: end_rect(tree, first.run, start)?,
		end: end_rect(tree, last.run, end)?,
	})
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 選んだ表示中の文字を返す。段落の間は改行でつなぐ。選んでいなければ `None`。
	pub fn selected_text(&self) -> Option<String> {
		let texts: Vec<String> = selected_parts(&self.tree)
			.iter()
			.map(|part| part_text(&self.tree, part))
			.filter(|text| !text.is_empty())
			.collect();

		(!texts.is_empty()).then(|| texts.join("\n"))
	}

	/// 表示した文字の選択をやめる。
	pub fn clear_selection(&mut self) {
		if self.tree.interaction.selection.take().is_some() {
			self.dirty = true;
		}
	}

	/// つまみを動かし始める。続けて [`Self::extend_selection`] を呼ぶと、この端が動く。
	pub fn hold_selection(&mut self, end: SelectionEnd) {
		if self.touched_input().is_some() {
			self.hold_input(end);
			return;
		}

		let parts = selected_parts(&self.tree);
		let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
			return;
		};
		let start = TextPoint {
			run: first.run,
			offset: first.range.start,
		};
		let finish = TextPoint {
			run: last.run,
			offset: last.range.end,
		};

		match end {
			SelectionEnd::Start => {
				// 終わりの位置は次の文字を指すので、選んだ最後の文字を始まりとする。
				let text = run_at(&self.tree, finish.run).map(Run::text);
				let last = text.and_then(|text| {
					text.get(..finish.offset)?
						.char_indices()
						.next_back()
						.map(|(offset, _)| offset)
				});
				let origin = TextPoint {
					offset: last.unwrap_or(finish.offset),
					..finish
				};

				self.select_between(finish, start, origin);
			}
			SelectionEnd::End => self.select_between(start, finish, start),
		}
	}

	/// 選択範囲を、画面の点に最も近い文字まで広げるか縮める。
	pub fn extend_selection(&mut self, point: Point) {
		self.refresh_input_focus();

		if let Some(input) = self.touched_input() {
			self.extend_input(input, point);
			return;
		}

		let Some(selection) = &self.tree.interaction.selection else {
			return;
		};
		let (anchor, origin) = (selection.anchor.at, selection.origin);
		let tree = &self.tree;
		let within = containing_owner(tree, origin).and_then(|owner| text_bounds(tree, owner));
		let order = |at: TextPoint| text_order(tree, at);
		let under = hit_text(tree, point)
			.filter(|at| source_at(tree, *at).is_some_and(|id| is_selectable(tree, id)))
			.filter(|at| {
				within
					.is_none_or(|(first, last)| (order(first)..=order(last)).contains(&order(*at)))
			});
		let Some(mut focus) = under.or_else(|| nearest_text(tree, point, within)) else {
			return;
		};

		// 段落の途中だけが `contain` のときは、その端で止める。
		if let Some((first, last)) = within {
			if order(focus) < order(first) {
				focus = first;
			} else if order(focus) > order(last) {
				focus = last;
			}
		}

		// `all` の要素にかかった端は、要素の端まで広げる。
		let whole = |at: TextPoint| {
			let owner = whole_owner(tree, at)?;

			text_bounds(tree, owner)
		};
		let (first, last) = whole(origin).unwrap_or((anchor, anchor));
		let (start, end) = whole(focus).unwrap_or((focus, focus));
		let (anchor, focus) = match order(focus) < order(origin) {
			true => (last, start),
			false => (first, end),
		};

		self.select_between(anchor, focus, origin);
	}

	/// 点の下の文字から選択を始め、始められたかを返す。`word` なら単語を選ぶ。
	pub(crate) fn start_selection(&mut self, point: Point, word: bool) -> bool {
		self.refresh_input_focus();
		let found = hit_text(&self.tree, point).filter(|at| can_start_selection(&self.tree, *at));
		let Some(at) = found else {
			return false;
		};

		if let Some((first, last)) =
			whole_owner(&self.tree, at).and_then(|owner| text_bounds(&self.tree, owner))
		{
			self.select_between(first, last, at);
			return true;
		}

		let text = run_at(&self.tree, at.run).map(Run::text);
		let range = text
			.filter(|_| word)
			.and_then(|text| word_at(&text, at.offset))
			.unwrap_or(at.offset..at.offset);

		self.select_between(
			TextPoint {
				offset: range.start,
				..at
			},
			TextPoint {
				offset: range.end,
				..at
			},
			at,
		);
		true
	}

	/// 2つの位置の間を選ぶ。`origin` は選び始めた文字の位置。
	fn select_between(&mut self, anchor: TextPoint, focus: TextPoint, origin: TextPoint) {
		let anchor = End::new(&self.tree, anchor);
		let focus = End::new(&self.tree, focus);

		if let (Some(anchor), Some(focus)) = (anchor, focus) {
			self.tree.interaction.selection = Some(Selection {
				anchor,
				focus,
				origin,
			});
			self.dirty = true;
		}
	}

	/// 選べる文字をすべて選び、文字があったかを返す。
	fn select_all_runs(&mut self) -> bool {
		let runs = text_runs(&self.tree);
		let (Some(first), Some(last)) = (runs.first(), runs.last()) else {
			return false;
		};
		let end = run_at(&self.tree, *last).map_or(0, |run| run.text().len());

		self.select_between(
			TextPoint {
				run: *first,
				offset: 0,
			},
			TextPoint {
				run: *last,
				offset: end,
			},
			TextPoint {
				run: *first,
				offset: 0,
			},
		);
		true
	}

	/// 入力欄にフォーカスがないときの命令を行い、処理したかを返す。
	pub(crate) fn edit_selection(&mut self, command: EditCommand) -> bool {
		self.refresh_input_focus();
		self.settle_selection();

		match command {
			EditCommand::Copy => match self.selected_text() {
				Some(text) => {
					self.platform.write_clipboard(&text);
					true
				}
				None => false,
			},
			EditCommand::SelectAll => self.select_all_runs(),
			_ => false,
		}
	}

	/// 配置の後に、使えなくなった選択をやめ、両端の位置をホストに伝える。
	pub(crate) fn settle_selection(&mut self) {
		let selection = self.tree.interaction.selection.as_ref();
		let is_valid = selection.is_some_and(|selection| {
			selection.anchor.is_valid(&self.tree) && selection.focus.is_valid(&self.tree)
		});

		// 入力欄を編集している間は、コピーの対象を入力欄だけにする。
		if !is_valid || self.focused_input().is_some() {
			self.clear_selection();
		}

		let area = match selection_area(&self.tree) {
			None => self.input_area(),
			area => area,
		};

		if area != self.input.reported_selection {
			self.input.reported_selection = area;
			self.platform.set_text_selection(area);
		}
	}
}
