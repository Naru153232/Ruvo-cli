//! 隣り合う文字列を1つの段落にまとめる。`text` の中の `text` は、同じ段落の書式の違う部分になる。

use std::ops::Range;
use std::rc::Rc;

use ruvo_platform::{
	Color, Exclusion, InlineAlign, InlineBox, NodeId, Paragraph, Rect, Size, Span, TextLayout,
	TextSystem,
};

use crate::css::length::Length;
use crate::css::style::{Display, Outer, Style, VerticalAlign, WhiteSpace};
use crate::layout::Item;
use crate::text_transform::{Case, Shifts, ends_in_word};
use crate::tree::{Content, Node, NodeLayout, Tree};

/// 1つの段落。
pub struct Run {
	/// 元の要素と、その文字が段落の中で終わる位置。
	pub sources: Box<[(NodeId, usize)]>,
	/// 選択の色が同じ部分の終わる位置と、その色。すべて標準の色なら空にする。
	pub selection_colors: Box<[(usize, Option<Color>)]>,
	pub paragraph: Paragraph,
	/// 文中の要素。`paragraph.boxes` と同じ順に並べる。
	pub boxes: Box<[Enclosing]>,
	/// `text-transform` で変えた部分の、元の文字。前から順に並べる。
	originals: Box<[Original]>,
	/// 右から左へ書く段落か。
	pub rtl: bool,
	/// 使った幅ごとの配置の結果。
	layouts: Vec<(Option<u32>, Rc<dyn TextLayout>)>,
	/// 文章の途中にある浮動要素と、その前にある文字の終わりの位置。
	pub floats: Box<[(NodeId, usize)]>,
	/// いま見せている配置。
	pub shown: Option<Rc<dyn TextLayout>>,
	/// 親の枠の左上を原点とする位置。
	pub rect: Rect,
	/// 配置した後に変わった色。`shown` が描く色の代わりに使う。
	pub tint: Option<Color>,
}

/// 表示する前に変えた文字の、元の文字。
struct Original {
	/// 段落の中での、変えた後の範囲。
	range: Range<usize>,
	text: String,
	shifts: Shifts,
}

/// 段落の一部を囲む、文中の要素。
pub struct Enclosing {
	pub id: NodeId,
	/// 始まりと終わりに空ける余白。割合は、段落の幅が基準になる。
	sides: [[Length; 2]; 2],
	/// 枠線も含めて、割合によらず空ける幅。
	borders: [f32; 2],
}

impl Enclosing {
	/// 始まりと終わりに空ける幅を返す。
	fn widths(&self, base: f32) -> [f32; 2] {
		std::array::from_fn(|side| {
			let lengths = self.sides[side].iter().map(|length| length.resolve(base));

			self.borders[side] + lengths.sum::<f32>()
		})
	}

	/// 段落の幅で、空ける幅が変わるかを返す。
	fn has_percent(&self) -> bool {
		self.sides
			.iter()
			.flatten()
			.any(|length| length.has_percent())
	}
}

/// 段落になる前の、書式ごとの文字列。
struct Segment<'a> {
	id: NodeId,
	text: &'a str,
	style: &'a Style,
	/// 直接囲む文中の要素の番号。
	owner: Option<usize>,
}

/// 段落になる前の、文字列と文中の要素。
#[derive(Default)]
struct Pieces<'a> {
	segments: Vec<Segment<'a>>,
	/// 要素と、外側の要素の番号。外側を先に並べる。
	nested: Vec<(NodeId, Option<usize>)>,
	/// 浮動要素と、その前にある `segments` の数。
	floats: Vec<(NodeId, usize)>,
}

/// 配置の結果として覚えておく幅の数。
const KEPT_LAYOUTS: usize = 4;

impl Run {
	/// メモリ警告時に、表示中の段落を残して別の幅で配置した結果を手放す。
	pub fn release_spare_memory(&mut self) {
		self.layouts.retain(|(_, layout)| {
			self.shown
				.as_ref()
				.is_some_and(|shown| Rc::ptr_eq(shown, layout))
		});
		self.layouts.shrink_to_fit();
	}

	/// 段落を `max_width` で配置する。同じ幅の結果は使い回す。
	pub fn layout(
		&mut self,
		text: &mut dyn TextSystem,
		max_width: Option<f32>,
	) -> Rc<dyn TextLayout> {
		let key = max_width.map(f32::to_bits);

		if let Some((_, layout)) = self.layouts.iter().find(|(width, _)| *width == key) {
			return layout.clone();
		}

		for (item, inner) in self.boxes.iter().zip(&mut self.paragraph.boxes) {
			if item.has_percent() {
				[inner.before, inner.after] = item.widths(max_width.unwrap_or(0.0));
			}
		}

		let layout = text.layout(&self.paragraph, max_width);

		if self.layouts.len() == KEPT_LAYOUTS {
			self.layouts.remove(0);
		}

		// 幅が変わらない行が多いので、初めは1つ分だけ確保する。
		if self.layouts.is_empty() {
			self.layouts.reserve_exact(1);
		}

		self.layouts.push((key, layout.clone()));
		layout
	}

	/// 行ごとに `exclusions` を避けて配置する。避け方は毎回変わりうるので、結果は覚えない。
	pub fn layout_around(
		&mut self,
		text: &mut dyn TextSystem,
		width: f32,
		exclusions: &[Exclusion],
	) -> Rc<dyn TextLayout> {
		for (item, inner) in self.boxes.iter().zip(&mut self.paragraph.boxes) {
			if item.has_percent() {
				[inner.before, inner.after] = item.widths(width);
			}
		}

		text.layout_around(&self.paragraph, width, exclusions)
	}

	/// 折り返さないときの大きさを返す。
	pub fn natural_size(&mut self, text: &mut dyn TextSystem) -> Size {
		let size = self.layout(text, None).size();

		Size {
			// 端数の誤差で折り返さないように切り上げる。
			width: (size.width * 64.0).ceil() / 64.0,
			..size
		}
	}

	/// 要素の色を、並べ直さずに反映する。段落の色が1つでないときは何もせず `false` を返す。
	pub fn recolor(&mut self, tree: &Tree) -> bool {
		let old = self.paragraph.spans.iter().map(|span| span.style.color);
		let new = (self.sources.iter()).map(|(id, _)| tree.nodes[id].style.text.visible_color());
		let (Some(_), Some(color)) = (only_color(old), only_color(new)) else {
			return false;
		};
		let mut lines = (self.paragraph.spans.iter()).flat_map(|span| &span.style.decorations);

		// 文字と違う色の線があると、まとめて塗り替えられない。
		if lines.any(|line| line.color.is_some()) {
			return false;
		}

		let has_shadows = |(id, _): &(NodeId, usize)| !tree.nodes[id].style.text.shadows.is_empty();

		// 影は文字とは別の色で描くので、まとめて塗り替えられない。
		if self.sources.iter().any(has_shadows) {
			return false;
		}

		for span in &mut self.paragraph.spans {
			span.style.color = color;
		}

		self.tint = Some(color);
		true
	}

	/// 段落の文字をつなげて返す。
	pub fn text(&self) -> String {
		self.paragraph
			.spans
			.iter()
			.map(|span| span.text.as_str())
			.collect()
	}

	/// 範囲の文字を、`text-transform` で変える前の文字で返す。文字の途中を指す範囲では `None`。
	pub fn source_text(&self, range: Range<usize>) -> Option<String> {
		let shown = self.text();
		let mut text = String::new();
		let mut at = range.start;

		for original in &self.originals {
			let start = original.range.start.max(range.start);
			let end = original.range.end.min(range.end);

			if start >= end {
				continue;
			}

			let from = original.shifts.to_source(start - original.range.start);
			let to = original.shifts.to_source_end(end - original.range.start);

			text.push_str(shown.get(at..start)?);
			text.push_str(original.text.get(from..to)?);
			at = end;
		}

		text.push_str(shown.get(at..range.end)?);
		Some(text)
	}

	/// 段落の中の位置にある文字列の、元の要素を返す。
	pub fn source_at(&self, offset: usize) -> Option<NodeId> {
		let found = self.sources.iter().find(|(_, end)| offset < *end);

		found.or(self.sources.last()).map(|(id, _)| *id)
	}
}

/// すべて同じ色なら、その色を返す。
fn only_color(mut colors: impl Iterator<Item = Color>) -> Option<Color> {
	let first = colors.next()?;

	colors.all(|color| color == first).then_some(first)
}

/// 子を、配置の単位に分ける。文字列の並びは段落にする。
///
/// 段落に入れた要素は自分では配置されないので、前に配置した結果が残らないように消す。
pub fn build_items(tree: &mut Tree, id: NodeId) -> (Vec<Item>, Vec<Run>) {
	let (items, runs, joined, dissolved) = split_children(tree, id);

	for child in joined {
		forget_layout(tree, child);
	}

	for child in dissolved {
		if let Some(node) = tree.get_mut(child) {
			node.layout = NodeLayout::default();
		}
	}

	(items, runs)
}

/// 段落に入れた要素と子孫の、配置の結果を消す。表示しない要素は、次に見せるときに配置し直す。
fn forget_layout(tree: &mut Tree, id: NodeId) {
	let mut stack = vec![id];

	while let Some(id) = stack.pop() {
		let Some(node) = tree.get_mut(id) else {
			continue;
		};

		if node.style.layout.display == Display::None {
			continue;
		}

		node.layout = NodeLayout::default();
		stack.extend(&node.children);
	}
}

/// 子を、書いた親と合わせて順に返す。`display: contents` の要素は、自分に続けて中の子も返す。
fn flat_children(tree: &Tree, id: NodeId) -> impl Iterator<Item = (NodeId, NodeId)> + '_ {
	// 通常は子の配列をそのまま読む。箱のない要素に入るときだけ、戻る先を覚える。
	let mut stack = Vec::new();
	let mut parent = id;
	let mut children = tree.nodes[&id].children.iter();

	std::iter::from_fn(move || {
		loop {
			if let Some(&child) = children.next() {
				let pair = (parent, child);
				let node = &tree.nodes[&child];

				if node.style.layout.display == Display::Contents {
					stack.push((parent, children.clone()));
					parent = child;
					children = node.children.iter();
				}

				return Some(pair);
			}

			(parent, children) = stack.pop()?;
		}
	})
}

/// 子を分けた結果と、段落に入れた要素と、箱のない要素を返す。
fn split_children(tree: &Tree, id: NodeId) -> (Vec<Item>, Vec<Run>, Vec<NodeId>, Vec<NodeId>) {
	let node = &tree.nodes[&id];
	let mut items = Vec::new();
	let mut runs = Vec::new();
	let mut pieces = Pieces::default();
	let mut joined = Vec::new();
	let mut dissolved = Vec::new();
	let mut finish = |pieces: &mut Pieces, items: &mut Vec<Item>| {
		if let Some(run) = build_run(tree, &node.style, std::mem::take(pieces)) {
			// 文字だけの行は段落が一つ。最初の push で複数の段落分を確保しない。
			if runs.is_empty() {
				runs.reserve_exact(1);
			}

			items.push(Item::Run(runs.len()));
			runs.push(run);
		}
	};

	for (holder, child) in flat_children(tree, id) {
		let child_node = &tree.nodes[&child];
		let floats = pieces.floats.len();

		if node.style.layout.display == Display::Block && floats_in_text(child_node) {
			// 前後の文字は、1つの段落のままにする。
			pieces.floats.push((child, pieces.segments.len()));
		} else if is_inline(tree, node, child_node) {
			// 箱のない要素の文字は、その要素の書式で並べる。
			collect(
				tree,
				child,
				&tree.nodes[&holder].style,
				holder,
				None,
				&mut pieces,
			);

			if child_node.element().is_some() {
				joined.push(child);
			}
		} else if child_node.style.layout.display == Display::Contents {
			// 子の位置の原点になるので、前の配置の結果を残さない。
			dissolved.push(child);
		} else if child_node.style.layout.display != Display::None {
			finish(&mut pieces, &mut items);
			items.push(Item::Node(child));
			continue;
		}

		// 文中の要素の中にある浮動要素も、段落を持つ要素が置く。
		let found = pieces.floats.get(floats..).unwrap_or_default();

		items.extend(found.iter().map(|(id, _)| Item::Node(*id)));
	}

	finish(&mut pieces, &mut items);
	(items, runs, joined, dissolved)
}

/// 文章の横に寄せる要素かを返す。
fn floats_in_text(node: &Node) -> bool {
	node.style.layout.is_float() && node.style.layout.display != Display::None
}

/// 段落の一部になるかを返す。表示しない要素は段落を分けないので、中を調べない。
fn is_inline(tree: &Tree, parent: &Node, node: &Node) -> bool {
	match node.content {
		Content::Text(_) => true,
		Content::Element(_) if node.style.layout.display == Display::None => true,
		// 中の子を、親の子として別に調べる。
		Content::Element(_) if node.style.layout.display == Display::Contents => {
			parent.style.layout.outer == Outer::Inline
				&& (node.children.iter()).all(|child| is_inline(tree, parent, &tree.nodes[child]))
		}
		Content::Element(_) => {
			let layout = &node.style.layout;
			// `<Text>` の中の `<Text>` と、ブロックの中の `display: inline` の要素。
			let nested = parent.tag() == "text" || parent.style.layout.outer == Outer::Inline;
			let in_text = nested && node.tag() == "text" && layout.outer != Outer::InlineBox;
			// `::before` などは、文章の中ならブロックの親でなくても段落に入る。
			let generated = node.tag().starts_with("::");
			let inline = layout.outer == Outer::Inline
				&& (parent.style.layout.display == Display::Block || generated && nested);

			(in_text || inline)
				&& !layout.is_out_of_flow()
				&& !layout.is_float()
				&& (node.children.iter()).all(|child| {
					let child = &tree.nodes[child];

					floats_in_text(child) || is_inline(tree, node, child)
				})
		}
	}
}

/// 文字列を、書かれた順に集める。
fn collect<'a>(
	tree: &'a Tree,
	id: NodeId,
	style: &'a Style,
	source: NodeId,
	owner: Option<usize>,
	pieces: &mut Pieces<'a>,
) {
	let node = &tree.nodes[&id];

	match &node.content {
		Content::Text(text) => pieces.segments.push(Segment {
			id: source,
			text,
			style,
			owner,
		}),
		Content::Element(_) if node.style.layout.display == Display::None => {}
		Content::Element(_) if floats_in_text(node) => {
			pieces.floats.push((id, pieces.segments.len()));
		}
		Content::Element(_) => {
			// 箱のない要素は、何も囲まない。
			let owner = match node.style.layout.display {
				Display::Contents => owner,
				_ => {
					pieces.nested.push((id, owner));
					Some(pieces.nested.len() - 1)
				}
			};

			for child in &node.children {
				collect(tree, *child, &node.style, id, owner, pieces);
			}
		}
	}
}

/// 段落の文中の要素を作る。`rtl` は、段落を右から左へ書くか。
fn enclosing(
	tree: &Tree,
	(id, parent): (NodeId, Option<usize>),
	rtl: bool,
	range: std::ops::Range<usize>,
) -> (Enclosing, InlineBox) {
	let style = &tree.nodes[&id].style;
	let layout = &style.layout;
	let font = style.text.scaled_font();
	let sides = if rtl { [1, 3] } else { [3, 1] };
	let item = Enclosing {
		id,
		sides: sides.map(|side| {
			[
				layout.margin[side].unwrap_or_default(),
				layout.padding[side],
			]
		}),
		borders: sides.map(|side| layout.border[side]),
	};
	let [before, after] = item.widths(0.0);
	let align = match layout.vertical_align {
		VerticalAlign::Baseline => InlineAlign::Baseline,
		VerticalAlign::Raise(length) => {
			// フォントが決める行の高さは、文字の大きさの 1.2 倍とみなす。
			let line = font.line_height.unwrap_or(font.size * 1.2);

			InlineAlign::Raise(length.resolve(line))
		}
		VerticalAlign::Sub => InlineAlign::Sub,
		VerticalAlign::Super => InlineAlign::Super,
		VerticalAlign::Middle => InlineAlign::Middle,
		VerticalAlign::TextTop => InlineAlign::TextTop,
		VerticalAlign::TextBottom => InlineAlign::TextBottom,
		VerticalAlign::Top => InlineAlign::Top,
		VerticalAlign::Bottom => InlineAlign::Bottom,
	};
	let inner = InlineBox {
		range,
		parent,
		before,
		after,
		style: font,
		align,
	};

	(item, inner)
}

/// 空白をまとめて段落を作る。見える文字がなければ `None`。
fn build_run(tree: &Tree, container: &Style, pieces: Pieces<'_>) -> Option<Run> {
	let mut spans: Vec<Span> = Vec::with_capacity(pieces.segments.len());
	let mut sources = Vec::with_capacity(pieces.segments.len());
	let mut selection_colors: Vec<(usize, Option<Color>)> = Vec::new();
	let has_colors = pieces
		.segments
		.iter()
		.any(|part| part.style.text.selection_color.is_some());
	let mut originals = Vec::new();
	let mut end = 0;
	// 文中の要素ごとの、囲む範囲の始まりと終わり。文字がなければ、始まりが終わりより後になる。
	let mut ranges = vec![(usize::MAX, 0); pieces.nested.len()];
	// 行の先頭では空白を捨てるので、空白の直後と同じに扱う。
	let mut after_space = true;

	for Segment {
		id,
		text,
		style,
		owner,
	} in pieces.segments
	{
		let mut text = collapse(text, style.text.white_space, &mut after_space);
		let transform = style.text.transform;
		// 単語は、要素の境目でも続く。
		let in_word = transform.case != Case::Keep
			&& ends_in_word(spans.iter().rev().flat_map(|span| span.text.chars().rev()));

		if let Some((shown, shifts)) =
			transform.apply(&text, keeps_spaces(style.text.white_space), in_word)
		{
			originals.push(Original {
				range: end..end + shown.len(),
				text: std::mem::replace(&mut text, shown),
				shifts,
			});
		}

		let mut next = owner.filter(|_| !text.is_empty());

		while let Some(index) = next {
			ranges[index].0 = ranges[index].0.min(end);
			ranges[index].1 = end + text.len();
			next = pieces.nested[index].1;
		}

		end += text.len();
		sources.push((id, end));

		if has_colors {
			match selection_colors.last_mut() {
				Some(last) if last.1 == style.text.selection_color => last.0 = end,
				_ => selection_colors.push((end, style.text.selection_color)),
			}
		}

		let mut font = style.text.scaled_font();

		font.color = style.text.visible_color();

		// 色を決めた線も、文字と一緒に隠す。
		if style.text.hidden {
			font.decorations.clear();
			font.shadows.clear();
		}

		spans.push(Span { text, style: font });
	}

	if !keeps_spaces(container.text.white_space) {
		let last = spans.iter_mut().rev().find(|span| !span.text.is_empty())?;

		if last.text.ends_with(' ') {
			last.text.pop();
			end -= 1;
			sources
				.iter_mut()
				.for_each(|source| source.1 = source.1.min(end));
		}
	}

	let last = spans.iter().rposition(|span| !span.text.is_empty())?;
	let tail = &mut spans[last].text;

	// 段落を閉じる改行は、次の行を作らない。
	if tail.ends_with('\n') {
		tail.pop();
		end -= 1;

		if tail.ends_with('\r') {
			tail.pop();
			end -= 1;
		}

		sources
			.iter_mut()
			.for_each(|source| source.1 = source.1.min(end));
	}

	// 改行だけの段落も、1行の高さを持つ。
	if end == 0 {
		spans.swap(0, last);
		spans.truncate(1);
	} else {
		spans.retain(|span| !span.text.is_empty());
	}

	let wrap = !matches!(
		container.text.white_space,
		WhiteSpace::NoWrap | WhiteSpace::Pre
	);

	let (boxes, inner): (Vec<_>, Vec<_>) = (pieces.nested.into_iter().zip(ranges))
		.map(|(nested, (start, last))| {
			let range = match start < end {
				true => start..last.min(end),
				false => 0..0,
			};

			enclosing(tree, nested, container.text.rtl, range)
		})
		.unzip();

	// 文字より前にある浮動要素は、段落の上端に置くので含めない。
	let floats = (pieces.floats.into_iter())
		.filter_map(|(id, count)| {
			let end = sources.get(count.checked_sub(1)?)?.1;

			(end > 0).then_some((id, end))
		})
		.collect();

	Some(Run {
		floats,
		sources: sources.into_boxed_slice(),
		selection_colors: selection_colors.into_boxed_slice(),
		originals: originals.into_boxed_slice(),
		paragraph: Paragraph {
			spans,
			align: container.text.align,
			rtl: container.text.rtl,
			wrap,
			ellipsis: match container.paint.line_clamp {
				Some((_, ellipsis)) => ellipsis,
				None => container.paint.ellipsis && !wrap,
			},
			max_lines: container.paint.line_clamp.map(|(lines, _)| lines),
			tabs: container.text.tabs(),
			boxes: inner,
		},
		boxes: boxes.into_boxed_slice(),
		rtl: container.text.rtl,
		layouts: Vec::new(),
		shown: None,
		rect: Rect::default(),
		tint: None,
	})
}

/// 空白をそのまま残す指定かを返す。
fn keeps_spaces(white_space: WhiteSpace) -> bool {
	matches!(white_space, WhiteSpace::Pre | WhiteSpace::PreWrap)
}

/// 続いた空白を1つにする。
fn collapse(text: &str, white_space: WhiteSpace, after_space: &mut bool) -> String {
	if keeps_spaces(white_space) {
		*after_space = text.ends_with([' ', '\n', '\t']);
		return text.to_owned();
	}

	let mut result = String::with_capacity(text.len());

	for character in text.chars() {
		match character {
			'\n' if white_space == WhiteSpace::PreLine => {
				if result.ends_with(' ') {
					result.pop();
				}

				result.push('\n');
				*after_space = true;
			}
			' ' | '\n' | '\r' | '\t' => {
				if !*after_space {
					result.push(' ');
				}

				*after_space = true;
			}
			_ => {
				result.push(character);
				*after_space = false;
			}
		}
	}

	result
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 空白の扱いを `white-space` ごとに確認する。
	#[test]
	fn whitespace_is_collapsed_by_mode() {
		let run = |text: &str, mode| collapse(text, mode, &mut true);

		assert_eq!(run("  a \n b ", WhiteSpace::Normal), "a b ");
		assert_eq!(run(" a \n  b", WhiteSpace::PreLine), "a\nb");
		assert_eq!(run(" a \n b", WhiteSpace::PreWrap), " a \n b");
	}
}
