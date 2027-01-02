//! Parleyで [`TextSystem`] を実装する。
//!
//! フォントは、macOSとiOSではCore Text、Androidでは `/system/etc/fonts.xml`、Linuxでは
//! fontconfig、WindowsではDirectWriteの一覧から探す。[`TextSystem::register_font`] で足した
//! フォントは、名前で選べるほか、OSのフォントにない文字を表示する候補にもなる。

mod around;
mod fonts;
mod inline;
mod result;

use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use parley::setting::Tag;
use parley::{
	Alignment, AlignmentOptions, BaseDirection, FontContext, FontFamily, FontFeature, FontFeatures,
	FontStyle, FontVariation, FontVariations, FontWeight, Language, LayoutContext, LineHeight,
	StyleRunBuilder, TextStyle as ParleyStyle, TextWrapMode, WhiteSpaceCollapse,
};
use ruvo_platform::{
	Color, Exclusion, FontFace, FontFaceSource, Paragraph, Span, TextAlign, TextLayout, TextStyle,
	TextSystem, has_color_glyphs,
};

use inline::{Inserts, Mark, insert, marks, vertical_align};
use result::{Arranged, Cut, ELLIPSIS, ParleyLayout, visible_end};

/// 折り返しとタブの幅は互いに影響するので、決まるまで配置し直す。その回数の上限。
const MAX_TAB_PASSES: usize = 8;

/// OS のフォントの一覧。作るには全ファイルの見出しを読むので、別のスレッドで先に用意できる。
pub struct SystemFonts(FontContext);

impl SystemFonts {
	/// OS のフォントを探す。
	pub fn load() -> Self {
		// Core Text がフォントを列挙するときの一時 URL や文字列を、ここで返す。
		// ヘッドレスでは次のイベントで自動解放する OS のプールがない。
		#[cfg(target_vendor = "apple")]
		let fonts = objc2::rc::autoreleasepool(|_| FontContext::new());
		#[cfg(not(target_vendor = "apple"))]
		let fonts = FontContext::new();

		Self(fonts)
	}
}

/// フォントの一覧と、配置に使う作業領域。
pub struct ParleyText {
	fonts: FontContext,
	registered: Vec<fonts::Registered>,
	context: LayoutContext<Color>,
	/// 漢字の字形を選ぶ言語。
	language: Option<Language>,
}

impl Default for ParleyText {
	/// [`Self::new`] と同じ。
	fn default() -> Self {
		Self::new()
	}
}

impl ParleyText {
	/// OSのフォントを使えるようにする。
	pub fn new() -> Self {
		Self::with_fonts(SystemFonts::load())
	}

	/// 先に探しておいた OS のフォントを使う。
	pub fn with_fonts(fonts: SystemFonts) -> Self {
		Self {
			fonts: fonts.0,
			registered: Vec::new(),
			context: LayoutContext::new(),
			language: None,
		}
	}

	/// OSの言語を伝える。例: `ja-JP`。かなのない漢字だけの文字列の、字形の選び方に使う。
	pub fn set_language(&mut self, language: &str) {
		self.language = Language::parse(language).ok();
	}

	/// 段落の言語を返す。かなを含むなら、OSの言語によらず日本語とみなす。
	fn language_of(&self, text: &str) -> Option<Language> {
		let is_kana = |character| matches!(character, '\u{3041}'..='\u{30ff}');

		match text.contains(is_kana) {
			true => Language::parse("ja").ok(),
			false => self.language,
		}
	}

	/// 段落を字形にする。行にはまだ分けない。
	///
	/// タブは空白の字形にし、`tabs` にある幅を後ろに足す。足りない分は 0 とみなす。
	fn shape(&mut self, paragraph: &Paragraph, tabs: &[f32]) -> Arranged {
		// 1つの書式だけなら、言語や改行の判定に元の文字列をそのまま使える。
		let source = match &paragraph.spans[..] {
			[span] => Cow::Borrowed(span.text.as_str()),
			spans => Cow::Owned(spans.iter().map(|span| &*span.text).collect::<String>()),
		};
		let marks = marks(paragraph, &source);
		let mut marks = marks.iter().peekable();
		let mut tabs = tabs.iter().copied();
		let language = self.language_of(&source);
		let mut builder = self.context.style_run_builder(&mut self.fonts, 1.0, false);

		// 指定がなければ、最初に現れる向きの決まった文字に合わせる。
		if paragraph.rtl {
			builder.set_base_direction(BaseDirection::Rtl);
		}

		let mut text = String::with_capacity(source.len());
		let mut inserts = Inserts::default();
		let mut spacers = Vec::new();
		// 書式の番号ごとの、直接囲む文中の要素。
		let has_boxes = !paragraph.boxes.is_empty();
		let mut owners = Vec::new();
		let mut lines = Vec::new();
		let mut shadows = Vec::new();
		let mut box_styles = Vec::with_capacity(paragraph.boxes.len());

		// 飾りのない段落は書式ごとの空の配列も持たない。タブにも同じ書式を使う。
		let mut decorate = |index: u16, style: &TextStyle| {
			let index = usize::from(index);

			if !style.decorations.is_empty() {
				lines.resize_with(index, Box::default);
				lines.push(style.decorations.clone().into_boxed_slice());
			}

			if !style.shadows.is_empty() {
				shadows.push((index, style.shadows.clone().into_boxed_slice()));
			}
		};

		// 最初の書式は、行の最小の高さを決める。
		if has_boxes {
			let base = base_style(paragraph);
			let optical = optical_size(base);
			builder.push_style(parley_style(base, language, paragraph.wrap, &optical), None);
			owners.push(None);
		}

		for (index, item) in paragraph.boxes.iter().enumerate() {
			let optical = optical_size(&item.style);
			let style = ParleyStyle {
				vertical_align: vertical_align(item.align),
				..parley_style(&item.style, language, paragraph.wrap, &optical)
			};
			let parent = item.parent.map(|parent| box_styles[parent]);

			box_styles.push(builder.push_style(style, parent));
			owners.push(Some(index));
		}

		let mut start = 0;

		for span in &paragraph.spans {
			let optical = optical_size(&span.style);
			let base = parley_style(&span.style, language, paragraph.wrap, &optical);
			let end = start + span.text.len();
			let owner = innermost(paragraph, start..end);
			let parent = owner.map(|owner| box_styles[owner]);

			while let Some((at, marks)) = marks.next_if(|(at, _)| *at <= start) {
				let from = text.len();

				insert(&mut text, *at, marks, &mut inserts, &mut spacers);
				spaced(
					&mut builder,
					&mut owners,
					(from..text.len(), marks),
					paragraph,
					&box_styles,
					language,
				);
			}

			let index = builder.push_style(base.clone(), parent);

			if has_boxes {
				owners.push(owner);
			}

			decorate(index, &span.style);

			for part in span.text.split_inclusive('\t') {
				let words = part.strip_suffix('\t').unwrap_or(part);
				let from = text.len();

				text.push_str(words);

				if !words.is_empty() || part.is_empty() {
					builder.push_style_run(index, from..text.len());
				}

				if words.len() < part.len() {
					let tab = ParleyStyle {
						word_spacing: tabs.next().unwrap_or(0.0),
						..base.clone()
					};
					let index = builder.push_style(tab, parent);
					let from = text.len();

					if has_boxes {
						owners.push(owner);
					}

					decorate(index, &span.style);
					text.push(' ');
					builder.push_style_run(index, from..text.len());
				}
			}

			start = end;
		}

		for (at, marks) in marks {
			let from = text.len();

			insert(&mut text, *at, marks, &mut inserts, &mut spacers);
			spaced(
				&mut builder,
				&mut owners,
				(from..text.len(), marks),
				paragraph,
				&box_styles,
				language,
			);
		}

		for spacer in spacers {
			builder.push_inline_box(spacer);
		}

		Arranged {
			layout: builder.build(text),
			inserts,
			owners: owners.into_boxed_slice(),
			lines: lines.into_boxed_slice(),
			colored: !shadows.is_empty() && has_color_glyphs(&source),
			shadows: shadows.into_boxed_slice(),
			boxes: paragraph.boxes.clone().into_boxed_slice(),
		}
	}

	/// 段落を字形にし、行の中の位置に合わせてタブの幅を決める。
	fn shape_with_tabs(&mut self, paragraph: &Paragraph, width: Option<f32>) -> Arranged {
		let mut arranged = self.shape(paragraph, &[]);
		let offsets = tab_offsets(paragraph);
		let Some(first) = paragraph.spans.first().filter(|_| !offsets.is_empty()) else {
			return arranged;
		};
		let style = paragraph
			.tabs
			.style
			.as_ref()
			.unwrap_or(&first.style)
			.clone();
		let letter_spacing = style.letter_spacing;
		let space = alone(paragraph, " ", style);
		let mut blank = self.shape(&space, &[]).layout;

		blank.break_all_lines(None);
		let space = blank.full_width() - letter_spacing;
		let mut tabs = vec![0.0; offsets.len()];
		// 折り返さなければ、行の分け方はタブの幅で変わらない。
		let passes = match paragraph.wrap && width.is_some() {
			true => MAX_TAB_PASSES,
			false => 1,
		};

		for _ in 0..passes {
			arranged.layout.break_all_lines(width);
			let next = tab_widths(&arranged, &offsets, &tabs, |position| {
				(paragraph.tabs.size).end(position, space, letter_spacing)
			});
			let is_settled = (next.iter().zip(&tabs)).all(|(new, old)| (new - old).abs() < 0.01);

			if is_settled {
				break;
			}

			tabs = next;
			arranged = self.shape(paragraph, &tabs);
		}

		arranged
	}

	/// 行に分けて揃える。
	fn arrange(&mut self, paragraph: &Paragraph, max_width: Option<f32>) -> Arranged {
		self.arrange_around(paragraph, max_width, &[])
	}

	/// 行ごとに `exclusions` を避けて分け、揃える。
	fn arrange_around(
		&mut self,
		paragraph: &Paragraph,
		max_width: Option<f32>,
		exclusions: &[Exclusion],
	) -> Arranged {
		// 幅の計算の誤差で、収まるはずの行が折り返すのを防ぐ。
		let width = max_width.map(|width| width + 0.01);
		let mut arranged = self.shape_with_tabs(paragraph, width);
		let layout = &mut arranged.layout;
		let alignment = match paragraph.align {
			TextAlign::Start => Alignment::Start,
			TextAlign::Center => Alignment::Center,
			TextAlign::End => Alignment::End,
			TextAlign::Justify => Alignment::Justify,
		};

		// Parley は改行位置を決めるときに、その時点の行揃えを反映する。
		layout.set_alignment(alignment, AlignmentOptions::default());

		match max_width.filter(|_| !exclusions.is_empty()) {
			Some(width) => around::break_lines(layout, width, exclusions),
			None => layout.break_all_lines(width),
		}

		arranged
	}

	/// `lines` 行より後を切り、`ellipsis` なら最後の行の末尾を「…」にする。
	fn clamp(
		&mut self,
		paragraph: &Paragraph,
		full: &Arranged,
		lines: usize,
		max_width: Option<f32>,
	) -> (Paragraph, Vec<Cut>) {
		let text: String = paragraph.spans.iter().map(|span| &*span.text).collect();
		let mut result = paragraph.clone();
		let Some(line) = full.layout.get(lines.saturating_sub(1)) else {
			return (result, Vec::new());
		};
		let range = full.range(&line);
		let line_end = visible_end(&text, range.clone());

		if !paragraph.ellipsis {
			result.spans = slice(paragraph, 0..line_end);
			result.boxes.iter_mut().for_each(|item| {
				// 切った先の余白は、行に残さない。
				if item.range.end > line_end {
					item.after = 0.0;
				}

				item.range.start = item.range.start.min(line_end);
				item.range.end = item.range.end.min(line_end);
			});

			// 空の段落にも、1行の高さと書式を残す。
			if result.spans.is_empty() {
				result.spans = paragraph.spans.iter().take(1).cloned().collect();
				result.spans.iter_mut().for_each(|span| span.text.clear());
			}

			return (result, Vec::new());
		}

		let mark = alone(paragraph, ELLIPSIS, style_before(paragraph, line_end));
		let width = max_width.unwrap_or(f32::INFINITY);
		let room = (width - self.arrange(&mark, None).layout.width()).max(0.0);
		let mut used = 0.0;
		let mut end = line_end;

		for (start, advance) in full.advances(&line) {
			used += advance;

			if used > room && start < line_end {
				end = start;
				break;
			}
		}

		let end = range.start + text[range.start..end].trim_end().len();

		result.spans = slice(paragraph, 0..end);
		result.spans.extend(mark.spans);

		let cuts = vec![Cut {
			hidden: end..text.len(),
		}];

		cut_boxes(&mut result, &cuts);
		(result, cuts)
	}

	/// 収まらない行の末尾を「…」に置き換え、隠した範囲と共に返す。
	fn truncate(
		&mut self,
		paragraph: &Paragraph,
		full: &Arranged,
		width: f32,
	) -> (Paragraph, Vec<Cut>) {
		let text: String = paragraph.spans.iter().map(|span| &*span.text).collect();
		let mut result = paragraph.clone();
		let mut cuts = Vec::new();
		let mut copied = 0;

		result.spans.clear();

		for line in full.layout.lines() {
			let metrics = line.metrics();
			let range = full.range(&line);
			let line_end = visible_end(&text, range.clone());

			if metrics.advance - metrics.hanging_advance <= width + 0.01 || line_end == range.start
			{
				continue;
			}

			let mark = alone(paragraph, ELLIPSIS, style_before(paragraph, line_end));
			let room = (width - self.arrange(&mark, None).layout.width()).max(0.0);
			let mut used = 0.0;
			let mut end = range.start;

			for (start, advance) in full.advances(&line) {
				end = start;
				used += advance;

				if used > room {
					break;
				}
			}

			result.spans.extend(slice(paragraph, copied..end));
			result.spans.extend(mark.spans);
			cuts.push(Cut {
				hidden: end..line_end,
			});
			copied = line_end;
		}

		result.spans.extend(slice(paragraph, copied..text.len()));
		cut_boxes(&mut result, &cuts);
		(result, cuts)
	}
}

/// 数字の幅だけを書体側で揃える。計測と描画のどちらにも同じ指定を渡す。
const TABULAR_NUMS: [FontFeature; 1] = [FontFeature::new(Tag::new(b"tnum"), 1)];

/// iOS の UI 書体は同じ太さでも本文と見出しで字形と字幅が異なる。
/// 論理サイズを可変軸に渡す。書式ごとにヒープを確保せず、その場で Parley に読み取らせる。
fn optical_size(style: &TextStyle) -> [FontVariation; 1] {
	[FontVariation::new(Tag::new(b"opsz"), style.size)]
}

/// 書式を Parley の値にする。飾り線は、配置の後に別に描く。
fn parley_style<'a>(
	style: &'a TextStyle,
	language: Option<Language>,
	wrap: bool,
	optical: &'a [FontVariation; 1],
) -> ParleyStyle<'a, 'a, Color> {
	let system = cfg!(target_os = "ios")
		&& style
			.family
			.split(',')
			.next()
			.is_some_and(|first| first.trim().eq_ignore_ascii_case("system-ui"));
	ParleyStyle {
		font_variations: if system {
			FontVariations::from(optical)
		} else {
			FontVariations::empty()
		},
		font_family: FontFamily::Source(Cow::Borrowed(&style.family)),
		font_size: style.size,
		font_style: match style.italic {
			true => FontStyle::Italic,
			false => FontStyle::Normal,
		},
		font_weight: FontWeight::new(style.weight.into()),
		font_features: if style.tabular_nums {
			FontFeatures::from(&TABULAR_NUMS)
		} else {
			FontFeatures::empty()
		},
		locale: language,
		brush: style.color,
		line_height: match style.line_height {
			Some(height) => LineHeight::Absolute(height),
			None => LineHeight::NORMAL,
		},
		letter_spacing: style.letter_spacing,
		text_wrap_mode: match wrap {
			true => TextWrapMode::Wrap,
			false => TextWrapMode::NoWrap,
		},
		// 空白はEngineがまとめている。
		white_space_collapse: WhiteSpaceCollapse::Preserve,
		..ParleyStyle::default()
	}
}

/// 挟んだ文字のそれぞれに、囲む要素の書式を付ける。字間は足さない。
fn spaced(
	builder: &mut StyleRunBuilder<'_, Color>,
	owners: &mut Vec<Option<usize>>,
	(range, marks): (Range<usize>, &[Mark]),
	paragraph: &Paragraph,
	box_styles: &[u16],
	language: Option<Language>,
) {
	let mut start = range.start;

	for mark in marks {
		let (owner, len) = match mark {
			Mark::Joiner => (None, inline::JOINER.len_utf8()),
			Mark::Spacer { index, .. } => (Some(*index), inline::SPACER.len_utf8()),
		};
		let style = match owner {
			Some(owner) => &paragraph.boxes[owner].style,
			None => base_style(paragraph),
		};
		let optical = optical_size(style);
		let style = ParleyStyle {
			letter_spacing: 0.0,
			..parley_style(style, language, paragraph.wrap, &optical)
		};
		let index = builder.push_style(style, owner.map(|owner| box_styles[owner]));

		owners.push(owner);
		builder.push_style_run(index, start..start + len);
		start += len;
	}
}

/// 段落そのものの書式を返す。文中の要素のある段落には、必ずスパンがある。
fn base_style(paragraph: &Paragraph) -> &TextStyle {
	(paragraph.tabs.style.as_ref()).unwrap_or(&paragraph.spans[0].style)
}

/// 範囲を囲む、最も内側の文中の要素を返す。
fn innermost(paragraph: &Paragraph, range: Range<usize>) -> Option<usize> {
	(paragraph.boxes.iter()).rposition(|item| {
		item.range.start <= range.start && range.end <= item.range.end && !item.range.is_empty()
	})
}

/// 同じ設定で、1つの文字列だけの段落を作る。
fn alone(paragraph: &Paragraph, text: &str, style: TextStyle) -> Paragraph {
	Paragraph {
		spans: vec![Span {
			text: text.to_owned(),
			style,
		}],
		boxes: Vec::new(),
		..paragraph.clone()
	}
}

/// 省略した文字列に、文中の要素の範囲を合わせる。終わりを隠した要素は、省略記号まで囲む。
fn cut_boxes(paragraph: &mut Paragraph, cuts: &[Cut]) {
	for item in &mut paragraph.boxes {
		let is_hidden = |at: usize| (cuts.iter()).any(|cut| cut.hidden.contains(&at));

		// 始まりを隠した要素は、残った部分にも余白を付けない。
		if is_hidden(item.range.start) {
			item.before = 0.0;
		}

		if is_hidden(item.range.end - usize::from(item.range.end > 0)) {
			item.after = 0.0;
		}

		item.range = result::shown(cuts, item.range.start)..result::shown(cuts, item.range.end);
	}
}

/// 段落の中のタブの位置を返す。
fn tab_offsets(paragraph: &Paragraph) -> Vec<usize> {
	let mut offsets = Vec::new();
	let mut start = 0;

	for span in &paragraph.spans {
		offsets.extend(span.text.match_indices('\t').map(|(at, _)| start + at));
		start += span.text.len();
	}

	offsets
}

/// 行に分けた配置から、空白の字形の後ろに足すタブの幅を求める。
///
/// `current` は、今の配置で足してある幅。`tab_end` は、行の中の位置からタブの終わりを返す。
fn tab_widths(
	arranged: &Arranged,
	offsets: &[usize],
	current: &[f32],
	tab_end: impl Fn(f32) -> f32,
) -> Vec<f32> {
	let mut widths = current.to_vec();

	for line in arranged.layout.lines() {
		let mut position = 0.0;

		for (start, advance) in arranged.advances(&line) {
			let Ok(index) = offsets.binary_search(&start) else {
				position += advance;
				continue;
			};
			let end = tab_end(position);

			widths[index] = end - position - (advance - current[index]);
			position = end;
		}
	}

	widths
}

/// 段落の一部を、書式ごとの文字列にする。
fn slice(paragraph: &Paragraph, range: Range<usize>) -> Vec<Span> {
	let mut spans = Vec::new();
	let mut start = 0;

	for span in &paragraph.spans {
		let end = start + span.text.len();
		let from = range.start.max(start);
		let to = range.end.min(end);

		if from < to {
			spans.push(Span {
				text: span.text[from - start..to - start].to_owned(),
				style: span.style.clone(),
			});
		}

		start = end;
	}

	spans
}

/// 位置の直前にある文字の書式を返す。
fn style_before(paragraph: &Paragraph, offset: usize) -> TextStyle {
	let mut end = 0;
	let found = paragraph.spans.iter().find(|span| {
		end += span.text.len();
		offset <= end && !span.text.is_empty()
	});

	found.map(|span| span.style.clone()).unwrap_or_default()
}

impl TextSystem for ParleyText {
	/// 段落を配置する。
	fn layout(&mut self, paragraph: &Paragraph, max_width: Option<f32>) -> Rc<dyn TextLayout> {
		let arranged = self.arrange(paragraph, max_width);

		if let Some(lines) = paragraph.max_lines.map(|lines| lines as usize)
			&& arranged.layout.len() > lines
		{
			let (shorter, cuts) = self.clamp(paragraph, &arranged, lines, max_width);

			return Rc::new(ParleyLayout::new(self.arrange(&shorter, max_width), cuts));
		}

		if let Some(width) = max_width.filter(|_| paragraph.ellipsis)
			&& arranged.layout.width() > width + 0.01
		{
			let (shorter, cuts) = self.truncate(paragraph, &arranged, width);

			return Rc::new(ParleyLayout::new(self.arrange(&shorter, max_width), cuts));
		}

		Rc::new(ParleyLayout::new(arranged, Vec::new()))
	}

	/// 行ごとに範囲を避けて配置する。
	fn layout_around(
		&mut self,
		paragraph: &Paragraph,
		width: f32,
		exclusions: &[Exclusion],
	) -> Rc<dyn TextLayout> {
		let mut arranged = self.arrange_around(paragraph, Some(width), exclusions);
		let mut cuts = Vec::new();

		if let Some(lines) = paragraph.max_lines.map(|lines| lines.max(1) as usize)
			&& arranged.layout.len() > lines
		{
			// 省略記号は、最後に見せる行の幅に収める。
			let room = (arranged.layout.get(lines - 1)).map(|line| {
				let metrics = line.metrics();

				metrics.inline_max_coord - metrics.inline_min_coord
			});
			let (shorter, hidden) = self.clamp(paragraph, &arranged, lines, room);

			arranged = self.arrange_around(&shorter, Some(width), exclusions);
			cuts = hidden;
		}

		// 行の間に空きがあるので、行の高さの合計ではなく、最後の行の下端までを高さにする。
		let last = arranged.layout.lines().last();
		let bottom = last.map(|line| line.metrics().block_max_coord);
		let mut layout = ParleyLayout::new(arranged, cuts);

		layout.bottom = bottom;
		Rc::new(layout)
	}

	/// フォントを足し、書体の名前を返す。
	fn register_font(&mut self, bytes: Vec<u8>) -> Result<Vec<String>, String> {
		self.register(0, Arc::new(bytes))
	}

	/// Engine から渡された素材の中身を複製せずに登録する。
	fn register_font_asset(
		&mut self,
		key: u32,
		bytes: Arc<Vec<u8>>,
	) -> Result<Vec<String>, String> {
		self.register(key, bytes)
	}

	/// `@font-face` の別名と太さで登録する。
	fn register_font_face(
		&mut self,
		key: u32,
		face: &FontFace,
		source: FontFaceSource<'_>,
	) -> Result<(), String> {
		self.register_face(key, face, source)
	}

	/// 書体の削除で同名の別の太さやホスト用の書体が失われないようにする。
	fn release_font_assets(&mut self, keys: &[u32]) {
		self.release(keys);
	}

	/// 読み込んだフォントファイルのうち、使っていないものを手放す。
	fn trim(&mut self) {
		self.fonts.source_cache.prune(0, true);
		self.context = LayoutContext::new();
	}
}
