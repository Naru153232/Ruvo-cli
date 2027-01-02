//! 要素に当てはまる宣言を集め、優先順位の順に反映してスタイルを決める。

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use ruvo_platform::{Size, Viewport};

use super::apply::{Applied, Context, apply};
use super::color_mix;
use super::content;
use super::copy::copy_property;
use super::font_face::FontFaceRule;
use super::media::Facts;
use super::selector::{Element, OuterNames, Specificity};
use super::sheet::{ANONYMOUS, Declaration, Keyframes, Rule, Sheet, parse_inline, parse_sheet};
use super::style::{Display, LayoutStyle, Outer, PaintStyle, Style, TextScale};
use super::token::{Tok, Vars, expand_vars, has_container_unit, has_keyword};
use super::value::Units;

/// `accent-color` を持つ変数。標準のスタイルと部品が読む。
pub(crate) const ACCENT: &str = "--ruvo-accent";
/// 根の行の高さを持つ変数。
const ROOT_LINE: &str = "--ruvo-root-line-height";

/// すべてのスタイルシート。最初の1つはEngineの既定のスタイル。
pub struct StyleSet {
	default: Sheet,
	/// 届いた順。後のものほど優先する。
	sheets: Vec<Source>,
	/// 兄弟の増減で結果が変わりうるセレクターがあるか。
	pub depends_on_siblings: bool,
	/// `@container` があるか。
	pub has_containers: bool,
	/// `::before` か `::after` のルールがあるか。
	pub has_generated: bool,
	/// 擬似要素の初期値の `display: inline`。最も弱い宣言として使う。
	inline_display: Rc<[Declaration]>,
	/// `@media (platform: ...)` で調べるホストの名前。
	platform: String,
	/// `@layer` の、弱い順の番号。
	layers: Layers,
	/// ルールの索引。最初の照合で作り、ルールが変わったら捨てる。
	index: OnceCell<Index>,
}

impl StyleSet {
	/// 既定と今のシートで、祖先か兄弟の条件に使う名前を返す。
	pub fn outer_names(&self) -> OuterNames {
		let mut found = OuterNames::default();
		let own = self.sheets.iter().flat_map(|source| &source.sheet.rules);

		for rule in self.default.rules.iter().chain(own) {
			for selector in rule.selectors.iter() {
				selector.collect_outer(false, &mut found);
			}
		}

		found
	}
}

/// 層の名前ごとの、1から始まる弱い順の番号。名前は `layer_key` で作る。
type Layers = HashMap<String, usize>;

/// 1つのファイルの、元のCSSと解析した結果。
struct Source {
	id: String,
	css: String,
	sheet: Sheet,
}

/// ある時点の、アプリのルールとキーフレーム。中身は共有するので写しは小さい。
pub struct Snapshot {
	rules: Vec<Rule>,
	keyframes: Vec<Keyframes>,
	layers: Layers,
}

/// 要素ごとに調べるルールを絞る索引。番号は、既定と各ファイルのルールを順に数えたもの。
#[derive(Default)]
struct Index {
	/// 番号ごとの、ファイルの番号 (既定なら `None`) とその中の位置。
	rules: Vec<(Option<usize>, usize)>,
	/// 一番右の要素にクラスの条件があるセレクターは、そのクラスを持つ要素だけが調べる。
	classes: HashMap<Rc<str>, Vec<usize>>,
	/// それ以外は、すべての要素が調べる。
	others: Vec<usize>,
	/// `::before` と `::after` のルール。要素自身の照合では調べない。
	generated: [Vec<usize>; 2],
}

impl Index {
	/// 1本の索引なら、作成時に重複を除いて書いた順に並べてあるものをそのまま使う。
	fn candidates<E: Element>(&self, element: E, generated: Option<usize>) -> Cow<'_, [usize]> {
		if let Some(which) = generated {
			return Cow::Borrowed(&self.generated[which]);
		}

		let mut joined = Vec::new();

		element.each_class(&mut |class| {
			if let Some(list) = self.classes.get(class) {
				if joined.is_empty() {
					joined.reserve(self.others.len() + list.len());
					joined.extend_from_slice(&self.others);
				}
				joined.extend_from_slice(list);
			}
		});

		if joined.is_empty() {
			return Cow::Borrowed(&self.others);
		}

		// 同じルールが複数のクラスやタグの索引に入っていても、照合は1回に限る。
		joined.sort_unstable();
		joined.dedup();
		Cow::Owned(joined)
	}
}

/// 宣言を読むときの、要素の周りの値。
#[derive(Clone, Copy)]
pub struct Around<'a> {
	pub parent: &'a Style,
	/// 根の文字の大きさ。根自身では `None`。
	pub root_font_size: Option<f32>,
	pub viewport: &'a Viewport,
	/// `cqw` などの基準になる大きさ。
	pub query: Size,
	/// `revert` と `revert-layer` で戻す先。どちらもなければ `unset` と同じにする。
	pub origins: Option<Reverting<'a>>,
}

/// 宣言の強さの組。アプリが書いたかと、その中の層の番号。`!important` は区別しない。
type Group = (bool, usize);

/// 属性で書いた大きさの組。アプリの最も弱い層より弱い。
const HINTS: Group = (true, 0);
/// `@layer` の外に書いたルールの番号。
const UNLAYERED: usize = usize::MAX - 1;
/// `style` 属性の番号。
const INLINE: usize = usize::MAX;

/// 組ごとの、それより弱い宣言だけで求めたスタイル。`revert` などで使う組だけを持つ。
#[derive(Default)]
struct Origins(Vec<(Group, Style)>);

/// `revert` と `revert-layer` で戻す先と、いま読む宣言の組。
#[derive(Clone, Copy)]
pub struct Reverting<'a> {
	origins: &'a Origins,
	group: Group,
}

/// 集めた宣言と、その強さの組。
#[derive(Clone, Copy)]
struct Found<'a> {
	declaration: &'a Declaration,
	group: Group,
}

/// 並べ替えのキー。`!important`、作者、`style` 属性、層、詳細度、順番。
type Priority = (bool, bool, bool, usize, Specificity, usize);

impl Reverting<'_> {
	/// 値が `revert` か `revert-layer` だけなら、戻す先のスタイルを返す。
	fn find(&self, value: &[Tok]) -> Option<&Style> {
		let [Tok::Ident(keyword)] = value else {
			return None;
		};
		let group = match &**keyword {
			"revert" => HINTS,
			"revert-layer" => self.group,
			_ => return None,
		};

		(self.origins.0.iter())
			.find(|(own, _)| *own == group)
			.map(|(_, style)| style)
	}
}

impl Default for StyleSet {
	/// 既定のスタイルだけを持つ集まりを作る。
	fn default() -> Self {
		Self {
			default: parse_sheet(include_str!("default.css")),
			sheets: Vec::new(),
			depends_on_siblings: false,
			has_containers: false,
			has_generated: false,
			inline_display: parse_inline("display: inline").0,
			index: OnceCell::new(),
			platform: String::new(),
			layers: Layers::new(),
		}
	}
}

impl StyleSet {
	/// ホストの名前を覚える。起動時に一度だけ呼ぶ。
	pub fn set_platform(&mut self, name: &str) {
		self.platform = name.to_string();
	}

	/// 全ファイルを `styles` の順に置き換え、読めなかった部分の説明を返す。
	/// 中身が同じファイルは解析し直さない。
	pub fn replace(&mut self, styles: Vec<ruvo_protocol::Style>) -> Vec<String> {
		let mut old = std::mem::take(&mut self.sheets);
		let mut warnings = Vec::new();

		for ruvo_protocol::Style { id, css } in styles {
			let same = old.iter().position(|s| s.id == id && s.css == css);

			if let Some(index) = same {
				self.sheets.push(old.swap_remove(index));
				continue;
			}

			let sheet = parse_sheet(&css);

			warnings.extend(
				sheet
					.warnings
					.iter()
					.map(|warning| format!("{id}:{}: {}", warning.line, warning.message)),
			);
			self.sheets.push(Source { id, css, sheet });
		}

		self.update_flags();
		warnings
	}

	/// 読み込んでいる CSS の ID。更新の削除一覧には JS と素材の ID も混在する。
	pub(crate) fn ids(&self) -> impl Iterator<Item = &String> {
		self.sheets.iter().map(|source| &source.id)
	}

	/// ファイルを取り除く。1つでもあったかを返す。
	pub fn remove(&mut self, ids: &[String]) -> bool {
		let before = self.sheets.len();

		self.sheets.retain(|source| !ids.contains(&source.id));
		self.update_flags();
		self.sheets.len() != before
	}

	/// `@font-face` があるかを返す。
	pub(crate) fn has_font_faces(&self) -> bool {
		(self.sheets.iter()).any(|source| !source.sheet.font_faces.is_empty())
	}

	/// 今の画面で条件の成り立つ `@font-face` を、書いた順に返す。
	pub(crate) fn font_faces<'a>(
		&'a self,
		viewport: &'a Viewport,
	) -> impl Iterator<Item = &'a FontFaceRule> {
		let facts = Facts {
			viewport,
			host: &self.platform,
			vars: None,
		};

		(self.sheets.iter())
			.flat_map(|source| &source.sheet.font_faces)
			.filter(move |face| face.media.iter().all(|media| media.matches(facts)))
	}

	/// いまのルールとキーフレームを控える。
	pub fn snapshot(&self) -> Snapshot {
		let sheets = || self.sheets.iter().map(|source| &source.sheet);

		Snapshot {
			rules: sheets().flat_map(|sheet| &sheet.rules).cloned().collect(),
			keyframes: (sheets().flat_map(|sheet| &sheet.keyframes))
				.cloned()
				.collect(),
			layers: self.layers.clone(),
		}
	}

	/// 控えた時点から変わったルールを、変わる前と後の両方とも返す。
	/// キーフレームか層の順番が変わったときは、使う要素をルールから決められないので `None`。
	///
	/// 前後の同じ部分を除いた残りをすべて返す。残りの外側では順番の関係が変わらない。
	pub fn changed_since(&self, before: &Snapshot) -> Option<Vec<Rule>> {
		let now = self.snapshot();

		if now.keyframes != before.keyframes || now.layers != before.layers {
			return None;
		}

		let start = (before.rules.iter().zip(&now.rules))
			.take_while(|(old, new)| old == new)
			.count();
		let (old, new) = (&before.rules[start..], &now.rules[start..]);
		let end = (old.iter().rev().zip(new.iter().rev()))
			.take_while(|(old, new)| old == new)
			.count();

		Some([&old[..old.len() - end], &new[..new.len() - end]].concat())
	}

	/// 兄弟に依存するセレクターと、`@container` の有無と、層の順番を調べ直す。
	fn update_flags(&mut self) {
		self.index = OnceCell::new();
		self.layers = order_layers(&self.sheets);
		self.has_containers = (self.sheets.iter())
			.flat_map(|source| &source.sheet.rules)
			.any(|rule| {
				// 単位の基準になる大きさが変わったときも、計算し直す。
				!rule.containers.is_empty()
					|| (rule.declarations.iter()).any(|item| has_container_unit(&item.value))
			});
		self.depends_on_siblings = self
			.sheets
			.iter()
			.flat_map(|source| &source.sheet.rules)
			.flat_map(|rule| rule.selectors.iter())
			.any(|selector| selector.depends_on_siblings());
		self.has_generated = (self.sheets.iter())
			.flat_map(|source| &source.sheet.rules)
			.flat_map(|rule| rule.selectors.iter())
			.any(|selector| {
				selector
					.pseudo
					.and_then(|pseudo| pseudo.generated())
					.is_some()
			});
	}

	/// 層の番号を返す。`source` は、書かれたファイルの番号。
	fn layer_rank(&self, source: usize, layer: Option<&Rc<str>>) -> usize {
		layer.map_or(UNLAYERED, |name| {
			self.layers
				.get(&layer_key(source, name))
				.copied()
				.unwrap_or(UNLAYERED)
		})
	}

	/// 名前の一致する `@keyframes` を返す。強い層のもの、同じ層なら後から書いたものが優先する。
	pub fn keyframes(&self, name: &str) -> Option<&Keyframes> {
		let own = self.sheets.iter().enumerate().flat_map(|(index, source)| {
			(source.sheet.keyframes.iter()).map(move |keyframes| (index, keyframes))
		});

		own.filter(|(_, keyframes)| &*keyframes.name == name)
			.max_by_key(|(index, keyframes)| self.layer_rank(*index, keyframes.layer.as_ref()))
			.map(|(_, keyframes)| keyframes)
			.or_else(|| (self.default.keyframes.iter()).find(|keyframes| &*keyframes.name == name))
	}

	/// 要素のスタイルを計算する。`hints` は属性で書いた大きさで、アプリのどの CSS よりも弱い。
	pub fn compute<E: Element>(
		&self,
		element: E,
		hints: &[Declaration],
		inline: &[Declaration],
		parent: &Style,
		root_font_size: Option<f32>,
		viewport: &Viewport,
	) -> Style {
		let declarations = self.collect(element, None, hints, inline, parent, viewport);

		self.resolve(element, declarations, parent, root_font_size, viewport)
	}

	/// `::before` (0) か `::after` (1) の中身とスタイルを返す。作らないときは `None`。
	/// `parent` は、もとの要素のスタイル。
	pub fn compute_generated<E: Element>(
		&self,
		element: E,
		which: usize,
		parent: &Style,
		root_font_size: Option<f32>,
		viewport: &Viewport,
	) -> Option<(String, Style)> {
		let hints = &self.inline_display;
		let declarations = self.collect(element, Some(which), hints, &[], parent, viewport);
		let value = (declarations.iter().rev())
			.find(|found| &*found.declaration.name == "content")?
			.declaration
			.value
			.clone();
		let style = self.resolve(element, declarations, parent, root_font_size, viewport);
		let value = expand_vars(&value, &style.text.vars)?;
		let text = content::evaluate(&value, |name| element.attribute_text(name))?;

		Some((text, style))
	}

	/// 集めた宣言からスタイルを作る。
	fn resolve<E: Element>(
		&self,
		element: E,
		declarations: Vec<Found<'_>>,
		parent: &Style,
		root_font_size: Option<f32>,
		viewport: &Viewport,
	) -> Style {
		let query = query_size(element, viewport);
		let around = Around {
			parent,
			root_font_size,
			viewport,
			query,
			origins: None,
		};
		let mut groups: Vec<Group> = Vec::new();

		for found in &declarations {
			if has_keyword(&found.declaration.value, "revert") {
				groups.push(HINTS);
			}

			if has_keyword(&found.declaration.value, "revert-layer") {
				groups.push(found.group);
			}
		}

		crate::sort::unstable_by(&mut groups, Ord::cmp);
		groups.dedup();
		let mut origins = Origins::default();

		// 戻す先は、弱い宣言だけでもう一度計算して求める。弱い組の結果は、強い組の計算でも使う。
		for group in groups {
			let weaker = declarations.iter().filter(|found| found.group < group);
			let style = compute_style(weaker.copied().collect(), around, &origins);

			origins.0.push((group, style));
		}

		compute_style(declarations, around, &origins)
	}

	/// ルールの索引を作る。
	fn build_index(&self) -> Index {
		let default = (self.default.rules.iter().enumerate()).map(|(at, rule)| (None, at, rule));
		let own = (self.sheets.iter().enumerate()).flat_map(|(source, sheet)| {
			(sheet.sheet.rules.iter().enumerate()).map(move |(at, rule)| (Some(source), at, rule))
		});
		let mut index = Index::default();

		for (order, (source, at, rule)) in default.chain(own).enumerate() {
			index.rules.push((source, at));

			for selector in rule.selectors.iter() {
				let generated = selector.pseudo.and_then(|pseudo| pseudo.generated());
				let list = match (generated, selector.subject_class()) {
					(Some(which), _) => &mut index.generated[which],
					(None, Some(class)) => index.classes.entry(class.clone()).or_default(),
					(None, None) => &mut index.others,
				};

				if list.last() != Some(&order) {
					list.push(order);
				}
			}
		}

		index
	}

	/// 当てはまる宣言を、優先度の低い順に集める。`generated` があれば、その擬似要素の宣言。
	fn collect<'a, E: Element>(
		&'a self,
		element: E,
		generated: Option<usize>,
		hints: &'a [Declaration],
		inline: &'a [Declaration],
		parent: &Style,
		viewport: &Viewport,
	) -> Vec<Found<'a>> {
		let index = self.index.get_or_init(|| self.build_index());
		let candidates = index.candidates(element, generated);
		let mut found: Vec<((Priority, Group), &Declaration)> = Vec::new();
		let facts = Facts {
			viewport,
			host: &self.platform,
			vars: None,
		};

		for &order in candidates.iter() {
			let (source, at) = index.rules[order];
			let rule = match source {
				Some(source) => &self.sheets[source].sheet.rules[at],
				None => &self.default.rules[at],
			};
			let specificity = rule
				.selectors
				.iter()
				.filter(|selector| {
					let own = selector.pseudo.and_then(|pseudo| pseudo.generated());

					own == generated && selector.matches(element)
				})
				.map(|selector| selector.specificity)
				.max();
			let Some(specificity) = specificity else {
				continue;
			};

			let applies = rule.media.iter().all(|media| media.matches(facts))
				&& (rule.containers.iter())
					.all(|query| query.matches(element, viewport, &parent.text.vars));

			if applies {
				let group = match source {
					Some(index) => (true, self.layer_rank(index, rule.layer.as_ref())),
					None => (false, UNLAYERED),
				};

				found.extend(rule.declarations.iter().map(|declaration| {
					let important = declaration.important;
					// `!important` の付いた宣言は、弱い層のものほど優先する。
					let layer = if important {
						usize::MAX - group.1
					} else {
						group.1
					};
					let priority = (important, group.0, false, layer, specificity, order);

					((priority, group), declaration)
				}));
			}
		}

		found.extend(hints.iter().map(|declaration| {
			let priority = (false, true, false, HINTS.1, (0, 0, 0), 0);

			((priority, HINTS), declaration)
		}));

		found.extend(inline.iter().map(|declaration| {
			let priority = (declaration.important, true, true, INLINE, (0, 0, 0), 0);

			((priority, (true, INLINE)), declaration)
		}));

		// 既定の `view` は縦並びだが、アプリが `display` を書いたらCSSの初期値の横並びに戻す。
		if found.iter().any(|item| {
			item.0.1.0 && &*item.1.name == "display" && !has_keyword(&item.1.value, "revert")
		}) {
			found.retain(|item| &*item.1.name != "flex-direction" || item.0.1.0);
		}

		// 同じ優先度の宣言は書いた順を保つ。
		crate::sort::by_key(&mut found, |((priority, _), _)| *priority);
		found
			.into_iter()
			.map(|((_, group), declaration)| Found { declaration, group })
			.collect()
	}
}

/// 層を見分ける名前を返す。名前のない層と、その中の層は、ファイルごとに別のものにする。
fn layer_key(source: usize, name: &str) -> String {
	match name.contains(ANONYMOUS) {
		true => format!("{source}{name}"),
		false => name.to_string(),
	}
}

/// すべてのファイルの層を、弱い順に並べて番号を付ける。
///
/// 先に現れた層ほど弱く、層に直接書いたルールは、その中の層より強い。
fn order_layers(sheets: &[Source]) -> Layers {
	let mut seen: HashMap<String, usize> = HashMap::new();
	let mut layers: Vec<(Vec<usize>, String)> = Vec::new();

	for (index, source) in sheets.iter().enumerate() {
		for name in &source.sheet.layers {
			let key = layer_key(index, name);

			if seen.contains_key(&key) {
				continue;
			}

			let order = seen.len();

			seen.insert(key.clone(), order);

			// 外側の層は先に登録してある。
			let ends = name.match_indices('.').map(|(at, _)| at);
			let mut path: Vec<usize> = ends
				.filter_map(|end| seen.get(&layer_key(index, &name[..end])).copied())
				.collect();

			path.extend([order, usize::MAX]);
			layers.push((path, key));
		}
	}

	crate::sort::unstable_by(&mut layers, Ord::cmp);
	(layers.into_iter().enumerate())
		.map(|(index, (_, key))| (key, index + 1))
		.collect()
}

/// `cqw` などの基準になる大きさを返す。コンテナのない向きは、画面の大きさにする。
pub fn query_size<E: Element>(element: E, viewport: &Viewport) -> Size {
	let size = |needs_height| element.container(None, needs_height);

	Size {
		width: size(false).map_or(viewport.width, |size| size.width),
		height: size(true).map_or(viewport.height, |size| size.height),
	}
}

/// `all` が書き換えないプロパティかを返す。
fn survives_all(name: &str) -> bool {
	name.starts_with("--") || name == "direction"
}

/// 並べ替え済みの宣言からスタイルを作る。
fn compute_style(mut declarations: Vec<Found<'_>>, around: Around<'_>, origins: &Origins) -> Style {
	let parent = around.parent;

	// `all` はほぼすべての値を書き換えるので、それより弱い宣言は読まなくてよい。
	if let Some(last) = declarations
		.iter()
		.rposition(|item| &*item.declaration.name == "all")
	{
		let mut index = 0;

		declarations.retain(|item| {
			index += 1;
			index > last || survives_all(&item.declaration.name)
		});
	}

	let mut style = Style::inherit(parent);

	style.text.vars = compute_vars(&declarations, &parent.text.vars, origins);
	style.text.scale = TextScale::new(around.viewport.font_scale);
	apply_in_order(&mut style, &declarations, around, origins);

	// 根の行の高さは、子孫の `rlh` のために変数で渡す。
	if around.root_font_size.is_none() {
		let font = &style.text.font;
		let height = font.line_height.unwrap_or(font.size * 1.2);

		Rc::make_mut(&mut style.text.vars).insert(ROOT_LINE.into(), vec![Tok::Number(height)]);
	}

	// 片側に寄せる要素は、文章の一部にはならない。
	if style.layout.is_float() {
		style.layout.outer = Outer::Block;
	}

	style.settle_decorations(parent);
	style.motion.resolve();

	if !style.motion.animations.is_empty() {
		style.motion.important = (declarations.iter())
			.map(|found| found.declaration)
			.filter(|declaration| declaration.important)
			.map(|declaration| declaration.name.clone())
			.collect();
	}

	if style.layout.display == Display::None {
		style.motion = Default::default();
	}

	// 箱がないので、文字の書式の他は効かない。
	if style.layout.display == Display::Contents {
		style.layout = LayoutStyle {
			display: Display::Contents,
			..LayoutStyle::default()
		};
		style.paint = PaintStyle::default();
	}

	style
}

/// ほかの宣言が参照する値から順に反映する。各段階で優先順と記述順は変えない。
fn apply_in_order(
	style: &mut Style,
	declarations: &[Found<'_>],
	around: Around<'_>,
	origins: &Origins,
) {
	let around_of = |found: &Found<'_>| Around {
		origins: Some(Reverting {
			origins,
			group: found.group,
		}),
		..around
	};

	// `em` は文字の大きさに、`currentColor` は文字の色に、`flex-direction` は `display` に
	// 依存するので、先に反映する。`all` は、それより強い宣言の前に反映する。
	let first = |name: &str| {
		matches!(
			name,
			"all" | "font-size" | "color" | "display" | "direction"
		)
	};

	for found in declarations
		.iter()
		.filter(|item| first(&item.declaration.name))
	{
		apply_one(style, found.declaration, around_of(found));
	}

	if let Some(factor) = style.text.line_height_factor {
		style.text.font.line_height = Some(factor * style.text.font.size);
	}

	// 別の配列に分けたり並べ替えたりせず、優先順を保って `lh` の基準を先に決める。
	for found in declarations
		.iter()
		.filter(|item| &*item.declaration.name == "line-height")
	{
		apply_one(style, found.declaration, around_of(found));
	}

	for found in declarations {
		let name = &*found.declaration.name;

		if !name.starts_with("--") && name != "line-height" && !first(name) {
			apply_one(style, found.declaration, around_of(found));
		}
	}
}

/// 宣言を1つ反映する。
///
/// 変数を展開できない宣言と、展開した値が読めない宣言は、CSSの仕様どおり `unset` と同じにする。
/// 使えない値だとわかるのは優先する宣言を選んだ後なので、弱い宣言の値には戻さない。
pub fn apply_one(style: &mut Style, declaration: &Declaration, around: Around<'_>) {
	let Around { parent, .. } = around;
	let expanded;
	let value = if declaration.has_var {
		match expand_vars(&declaration.value, &style.text.vars) {
			Some(value) => {
				expanded = value;
				&expanded
			}
			None => {
				copy_property(style, &declaration.name, &Style::inherit(parent));
				return;
			}
		}
	} else {
		&declaration.value
	};

	let chosen = color_mix::scheme_value(value, around.viewport.color_scheme);
	let value = chosen.as_ref().unwrap_or(value);
	let source = (around.origins.as_ref()).and_then(|reverting| reverting.find(value));

	if let Some(source) = source {
		copy_property(style, &declaration.name, source);
		return;
	}

	let font_size = style.text.font.size;
	let line_height = style.text.font.line_height.unwrap_or(font_size * 1.2);
	let root_line_height = match style.text.vars.get(ROOT_LINE).map(Vec::as_slice) {
		Some([Tok::Number(height)]) => *height,
		_ => line_height,
	};
	let cx = Context {
		units: Units {
			font_size,
			root_font_size: around.root_font_size.unwrap_or(font_size),
			line_height,
			root_line_height,
			viewport: around.viewport,
			query: around.query,
		},
		parent,
	};

	if !declaration.has_var {
		// 読めるかは解析のときに確かめたので、写しを作らずに直接書き換える。
		apply(style, &declaration.name, value, &cx);
		return;
	}

	// 変数を展開した値は読めないこともあるので、読めたときだけ使う。
	let mut next = style.clone();

	if apply(&mut next, &declaration.name, value, &cx) == Applied::Yes {
		*style = next;
	} else {
		copy_property(style, &declaration.name, &Style::inherit(parent));
	}
}

/// 宣言を覚える変数の名前。`accent-color` は、継承と部品の色のために変数にする。
fn var_name(name: &Rc<str>) -> Rc<str> {
	match &**name {
		"accent-color" => ACCENT.into(),
		_ => name.clone(),
	}
}

/// 親の変数に、この要素の変数を重ねる。なければ親と共有する。
fn compute_vars(declarations: &[Found<'_>], parent: &Vars, origins: &Origins) -> Vars {
	let own = declarations.iter().filter(|found| {
		let name = &*found.declaration.name;

		name.starts_with("--") || name == "accent-color"
	});

	if own.clone().next().is_none() {
		return parent.clone();
	}

	let mut vars: HashMap<_, _> = (**parent).clone();

	for found in own.clone() {
		let declaration = found.declaration;
		let name = var_name(&declaration.name);
		let reverting = Reverting {
			origins,
			group: found.group,
		};
		// 変数の値が `initial` などだけなら、値でなく、ほかのプロパティと同じ指定になる。
		let keyword = match declaration.value.as_slice() {
			[Tok::Ident(keyword)] => &**keyword,
			_ => "",
		};

		match keyword {
			"initial" => {
				vars.remove(&name);
			}
			"inherit" | "unset" | "revert" | "revert-layer" => {
				let source = reverting.find(&declaration.value);
				let source = source.map_or(parent, |style| &style.text.vars);

				match source.get(&name) {
					Some(value) => vars.insert(name, value.clone()),
					None => vars.remove(&name),
				};
			}
			// `accent-color: auto` は、色を指定しない状態に戻す。
			"auto" if &*declaration.name == "accent-color" => {
				vars.remove(&name);
			}
			_ => {
				vars.insert(name, declaration.value.clone());
			}
		}
	}

	// 他の変数への参照は、CSSの仕様どおり、宣言した要素で展開してから子に継承する。
	let with_var = own
		.map(|found| found.declaration)
		.filter(|declaration| declaration.has_var);

	if with_var.clone().next().is_none() {
		return Rc::new(vars);
	}

	let all: Vars = Rc::new(vars.clone());

	for declaration in with_var {
		let name = var_name(&declaration.name);

		match expand_vars(&declaration.value, &all) {
			Some(value) => vars.insert(name, value),
			None => vars.remove(&name),
		};
	}

	Rc::new(vars)
}
