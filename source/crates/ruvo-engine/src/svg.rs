//! JSXに書いた `svg` 要素を、画像と同じ方法で描く。
//!
//! 中の `path` などは配置に加えず、`svg` ごとに1つのSVG文書へまとめる。文書はホストの
//! SVGの処理(ブラウザ、または `ruvo-svg`)に渡す。npmのアイコン部品もこの経路で描く。

use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

use ruvo_platform::{
	Color, JsEngine, LogLevel, NodeId, Platform, Size, TextSystem, VectorImage, Viewport,
};
use serde_json::Value;

use crate::css::cascade::{Around, apply_one};
use crate::css::length::Length;
use crate::css::sheet::{Declaration, parse_inline};
use crate::css::style::Style;
use crate::css::token::{Tok, Vars, expand_vars, tokenize};
use crate::css::value;
use crate::engine::Engine;
use crate::input::is_laid_out;
use crate::paint::content_rect;
use crate::tree::{Content, ElementData, ImageOwner, ImageState, Node, Tree};

/// `svg` の中に置く要素。`text` はRuvoの部品と同じ名前なので、`svg` の中でだけ加える。
const PARTS: [&str; 28] = [
	"g",
	"path",
	"circle",
	"rect",
	"line",
	"polyline",
	"polygon",
	"ellipse",
	"defs",
	"clipPath",
	"linearGradient",
	"radialGradient",
	"stop",
	"use",
	"symbol",
	"mask",
	"pattern",
	"marker",
	"tspan",
	"title",
	"desc",
	"filter",
	"feBlend",
	"feColorMatrix",
	"feFlood",
	"feGaussianBlur",
	"feOffset",
	"feComposite",
];

/// ハイフンでつなぐ属性。Reactの書き方では `strokeWidth` のように書く。
const PRESENTATION: [&str; 28] = [
	"fill",
	"fill-opacity",
	"fill-rule",
	"stroke",
	"stroke-width",
	"stroke-linecap",
	"stroke-linejoin",
	"stroke-miterlimit",
	"stroke-dasharray",
	"stroke-dashoffset",
	"stroke-opacity",
	"clip-path",
	"clip-rule",
	"stop-color",
	"stop-opacity",
	"vector-effect",
	"shape-rendering",
	"paint-order",
	"color-interpolation-filters",
	"flood-color",
	"flood-opacity",
	"text-anchor",
	"font-family",
	"font-size",
	"font-weight",
	"marker-start",
	"marker-mid",
	"marker-end",
];

/// 中の要素の `style` でだけ使える、塗りと線のほかの指定。一番外側では共通のCSSが扱う。
const INNER_STYLE: [&str; 18] = [
	"color",
	"opacity",
	"display",
	"visibility",
	"mask",
	"filter",
	"mix-blend-mode",
	"isolation",
	"x",
	"y",
	"cx",
	"cy",
	"r",
	"rx",
	"ry",
	"width",
	"height",
	"overflow",
];
/// 中の要素の `style` に書ける変形。まとめて1つの `transform` 属性に直す。
const TRANSFORMS: [&str; 5] = [
	"transform",
	"transform-origin",
	"translate",
	"rotate",
	"scale",
];
/// 色を値に持つ属性。
const COLORS: [&str; 5] = ["fill", "stroke", "stop-color", "flood-color", "color"];

/// 大きさの指定がまったくないときの値。HTMLに合わせる。
const DEFAULT_SIZE: (f32, f32) = (300.0, 150.0);
/// まとめる要素の深さの上限。SVGを読む側の上限より小さくする。
const MAX_DEPTH: usize = 100;
/// 読み込んだ結果を覚える数。超えたら、使っていないものを捨てる。
const CACHE_LIMIT: usize = 256;

/// `svg` ごとの、最後に描画用に直した内容。
#[derive(Default)]
pub struct SvgState {
	/// 属性や子が変わったか。
	pub stale: bool,
	/// 配置の後に、文書を作り直すか。
	redraw: bool,
	look: Option<Look>,
	markup: String,
}

impl SvgState {
	/// 作ったばかりの `svg` 要素。最初の描画で文書を作る。
	pub(crate) fn new() -> Self {
		Self {
			stale: true,
			..Default::default()
		}
	}
}

/// 文書の見た目を変える、CSSの値。
struct Look {
	color: Color,
	font_size: f32,
	vars: Vars,
}

impl Look {
	/// 計算済みのスタイルから取り出す。
	fn of(node: &Node) -> Self {
		let text = &node.style.text;

		Self {
			color: text.font.color,
			font_size: text.font.size,
			vars: text.vars.clone(),
		}
	}

	/// 今のスタイルと同じかを返す。変数は中身を比べず、同じ実体かだけを調べる。
	fn is_current(&self, node: &Node) -> bool {
		let text = &node.style.text;

		self.color == text.font.color
			&& self.font_size == text.font.size
			&& Rc::ptr_eq(&self.vars, &text.vars)
	}
}

/// 1つの `svg` から作った文書。
struct Document {
	markup: String,
	/// 文書の大きさ。
	frame: Size,
}

/// `svg` か、その中だけで使う要素の名前か。
pub fn is_part(tag: &str) -> bool {
	tag == "svg" || PARTS.contains(&tag)
}

/// `svg` に書いた `style` を、共通のCSSが扱う宣言だけにする。塗りと線は文書に入れる。
pub fn layout_style(text: &str) -> String {
	// 文字の大きさは `em` の基準なので、CSSにも残す。
	let kept = declarations(text)
		.filter(|(name, _)| name.starts_with("font") || !PRESENTATION.contains(name));

	kept.map(|(name, value)| format!("{name}: {value}"))
		.collect::<Vec<_>>()
		.join("; ")
}

/// 大きさの属性を、ブラウザと同じように CSS の宣言にする。単位のない数は px とみなす。
pub fn size_hint(name: &str, value: &Value) -> Option<Declaration> {
	let length = match value {
		Value::Number(number) => format!("{number}px"),
		Value::String(text) => match text.trim().parse::<f32>() {
			Ok(number) => format!("{number}px"),
			Err(_) => text.trim().to_owned(),
		},
		_ => return None,
	};
	let (declarations, _) = parse_inline(&format!("{name}: {length}"));

	declarations
		.iter()
		.find(|declaration| &*declaration.name == name)
		.cloned()
}

/// 中の要素の `style` のうち、使えない値の説明を返す。
pub fn style_warnings(text: &str) -> Vec<String> {
	let mut found = Vec::new();

	for (name, value) in declarations(text) {
		let is_known = match name {
			"transform-box" => value == "view-box",
			name if TRANSFORMS.contains(&name) => {
				!parse_inline(&format!("{name}: {value}")).0.is_empty()
			}
			name if COLORS.contains(&name) => is_paint(value),
			_ => true,
		};

		if !is_known {
			found.push(format!(
				"style inside svg is not supported: {name}: {value}"
			));
		}
	}

	found
}

/// 塗りの値として読めるかを返す。変数は使うときまでわからないので、読めるとみなす。
fn is_paint(value: &str) -> bool {
	let Some(tokens) = tokenize(value) else {
		return false;
	};

	crate::css::token::has_var(&tokens) || paint_text(&tokens, Color::BLACK).is_some()
}

/// 塗りの字句を、SVGの処理が読める書き方にする。読めなければ `None`。
fn paint_text(tokens: &[Tok], current: Color) -> Option<String> {
	const KEYWORDS: [&str; 7] = [
		"none",
		"currentcolor",
		"inherit",
		"initial",
		"unset",
		"context-fill",
		"context-stroke",
	];

	match tokens {
		[Tok::Ident(name)] if KEYWORDS.iter().any(|word| name.eq_ignore_ascii_case(word)) => {
			// SVGの処理は、大文字と小文字を区別する。
			Some(match name.eq_ignore_ascii_case("currentcolor") {
				true => "currentColor".to_owned(),
				false => name.to_ascii_lowercase(),
			})
		}
		[token @ Tok::Func(name, _)] if &**name == "url" => plain_token(token),
		// グラデーションなどが見つからないときの色。
		[token @ Tok::Func(name, _), fallback @ ..] if &**name == "url" => Some(format!(
			"{} {}",
			plain_token(token)?,
			paint_text(fallback, current)?
		)),
		[token] => value::color(token, current).map(hex),
		_ => None,
	}
}

/// 変数を展開した字句を、属性の文字列に戻す。属性に使わない字句は `None`。
fn plain_token(token: &Tok) -> Option<String> {
	Some(match token {
		Tok::Ident(name) => name.to_string(),
		Tok::Number(value) => value.to_string(),
		Tok::Percent(value) => format!("{}%", value * 100.0),
		Tok::Dim(value, unit) => format!("{value}{unit}"),
		Tok::Hash(value) => format!("#{value}"),
		Tok::Comma => ",".to_owned(),
		Tok::Func(name, args) => match (&**name, &args[..]) {
			("url", [Tok::Str(target)]) => format!("url({target})"),
			_ => return None,
		},
		Tok::Str(_) | Tok::Delim(_) | Tok::Names(_) => return None,
	})
}

/// SVGファイルを、比の違う枠の中央に収めるかを返す。`viewBox` がなければ引き伸ばす。
pub fn file_keeps_ratio(data: &[u8]) -> bool {
	/// 一番外側の要素を探す範囲。
	const HEAD: usize = 64 * 1024;

	let head = String::from_utf8_lossy(&data[..data.len().min(HEAD)]);
	let mut rest = &*head;

	// 注釈の中の `<svg` を、要素と間違えない。
	let root = loop {
		let comment = rest.find("<!--");
		let Some(start) = rest.find("<svg") else {
			return false;
		};

		match comment.filter(|at| *at < start) {
			None => break &rest[start..],
			Some(at) => match rest[at..].find("-->") {
				Some(end) => rest = &rest[at + end..],
				None => return false,
			},
		}
	};
	let root = &root[..root.find('>').unwrap_or(root.len())];
	let attribute = |name: &str| {
		let (_, value) = root.split_once(name)?;
		let value = value.trim_start().strip_prefix('=')?.trim_start();
		let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;

		value[1..].split(quote).next()
	};
	let is_centered = attribute("preserveAspectRatio").is_none_or(|value| {
		let mut words = value.split_whitespace();

		words.next() == Some("xMidYMid") && words.next() != Some("slice")
	});

	attribute("viewBox").is_some() && is_centered
}

/// `style` 属性を、名前と値の組に分ける。
fn declarations(text: &str) -> impl Iterator<Item = (&str, &str)> {
	text.split(';').filter_map(|declaration| {
		let (name, value) = declaration.split_once(':')?;

		Some((name.trim(), value.trim()))
	})
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 変わった `svg` の大きさと読み上げる文を決める。色と文字の大きさを使うので、
	/// スタイルの計算の後に呼ぶ。絵は、枠の大きさが決まってから [`Self::draw_svgs`] で作る。
	pub(crate) fn update_svgs(&mut self) {
		let changed: Vec<NodeId> = (self.tree.svgs.iter())
			.filter(|(id, state)| needs_update(&self.tree, **id, state))
			.map(|(id, _)| *id)
			.collect();

		for id in changed {
			let node = &self.tree.nodes[&id];
			let look = Look::of(node);
			let size = node.element().and_then(|element| {
				natural_size(element, view_box(element), node.style.text.font.size)
			});
			let title = title(&self.tree, node);
			let state = self.tree.svgs.entry(id).or_default();

			state.stale = false;
			state.look = Some(look);
			state.redraw = size.is_some();

			let Some(size) = size else {
				continue;
			};
			let Some(element) = self.tree.get_mut(id).and_then(Node::element_mut) else {
				continue;
			};
			let image = element
				.image
				.get_or_insert_with(|| Box::new(ImageState::new(0, "")));

			image.title = title;

			if image.size.replace(size) != Some(size) {
				self.tree.mark_layout(id);
			}
		}
	}

	/// 中身の枠の大きさに合わせて `svg` を描く。配置の後に呼ぶ。
	pub(crate) fn draw_svgs(&mut self) {
		let changed: Vec<(NodeId, Size)> = (self.tree.svgs.iter())
			.filter_map(|(id, state)| Some((*id, next_frame(&self.tree, *id, state)?)))
			.collect();

		for (id, frame) in changed {
			let node = &self.tree.nodes[&id];
			let document = document(&self.tree, node, &self.viewport, frame);
			let state = self.tree.svgs.entry(id).or_default();

			state.redraw = false;

			let Some(document) = document else {
				continue;
			};

			if state.markup == document.markup {
				continue;
			}

			state.markup.clone_from(&document.markup);
			self.show_svg(id, document);
		}
	}

	/// 文書を読んで、要素の画像を差し替える。
	fn show_svg(&mut self, node: NodeId, document: Document) {
		let Document { markup, frame } = document;
		let id = self.next_image;

		self.next_image += 1;

		let vector = match self.svg_cache.get(&markup) {
			Some(image) => Some(image.clone()),
			None => match self.platform.read_svg(markup.as_bytes()) {
				Some(Ok(image)) => Some(self.remember_svg(markup, image)),
				Some(Err(error)) => {
					let message = format!("Cannot draw the svg element: {error}");

					return self.log(LogLevel::Error, &message);
				}
				// ブラウザは後から結果を返す。
				None if self.platform.load_image_data(id, markup.as_bytes()) => None,
				None => {
					return self.log(
						LogLevel::Error,
						"svg elements cannot be drawn in this environment",
					);
				}
			},
		};
		let Some(image) = (self.tree.get_mut(node))
			.and_then(Node::element_mut)
			.and_then(|element| element.image.as_mut())
		else {
			return;
		};

		// 次の画像の用意ができるまで前の画像を見せ、色を変えたときのちらつきを防ぐ。
		let obsolete = (image.is_requested() && image.shown != Some(image.id)).then_some(image.id);

		image.id = id;
		image.vector = vector;
		image.frame = Some(frame);

		if let Some(previous) = obsolete {
			self.tree.image_owners.remove(&previous);
			self.platform.release_image(previous);
		}

		self.tree.image_owners.insert(id, ImageOwner::Node(node));
		self.dirty = true;
	}

	/// 同じ絵柄を何度も読まないように、読んだ結果を覚える。
	fn remember_svg(&mut self, markup: String, image: VectorImage) -> Rc<VectorImage> {
		if !image.unsupported.is_empty() {
			let names = image.unsupported.join("、");
			let message = format!("Showing without unsupported svg element features: {names}");

			self.log(LogLevel::Warn, &message);
		}

		if self.svg_cache.len() >= CACHE_LIMIT {
			self.svg_cache
				.retain(|_, image| Rc::strong_count(image) > 1);
		}

		let image = Rc::new(image);

		self.svg_cache.insert(markup, image.clone());
		image
	}
}

/// 文書を作り直すかを返す。別の `svg` の中にあるものは、外側の文書に含める。
fn needs_update(tree: &Tree, id: NodeId, state: &SvgState) -> bool {
	let Some(node) = tree.get(id).filter(|node| node.styled) else {
		return false;
	};
	let is_current = (state.look.as_ref()).is_some_and(|look| look.is_current(node));

	!is_inner(tree, node) && (state.stale || !is_current)
}

/// 別の `svg` の中にあるかを返す。
fn is_inner(tree: &Tree, node: &Node) -> bool {
	(node.parent)
		.and_then(|parent| tree.get(parent))
		.is_some_and(|parent| is_part(parent.tag()))
}

/// ネイティブ部品の絵柄は二重に描かないよう、入れ物から下を非表示にしている。
/// 最初に見える祖先がその部品のときだけ、別の描画先に渡す SVG を用意する。
fn is_native_icon(tree: &Tree, id: NodeId) -> bool {
	tree.path(id)
		.skip(1)
		.filter_map(|parent| tree.get(parent))
		.find(|parent| !parent.style.text.hidden)
		.and_then(Node::element)
		.is_some_and(ElementData::uses_icon_slots)
}

/// 文書を作り直すときの、新しい文書の大きさを返す。今の絵をそのまま使えるなら `None`。
///
/// `viewBox` があれば、同じ比の枠には拡大と縮小だけで合うので、作り直さない。
fn next_frame(tree: &Tree, id: NodeId, state: &SvgState) -> Option<Size> {
	let node = tree.get(id)?;
	let element = node.element()?;
	let image = element.image.as_ref()?;

	if !state.redraw && image.frame.is_none() || is_inner(tree, node) {
		return None;
	}

	let area = content_rect(node, node.layout.rect);

	// 隠した要素は、表示するまで作らない。
	if area.width <= 0.0 || area.height <= 0.0 {
		return None;
	}

	let area = Size {
		width: area.width,
		height: area.height,
	};
	let has_view = view_box(element).is_some();
	let is_stretched = (element.text("preserveAspectRatio"))
		.is_some_and(|value| value.trim_start().starts_with("none"));
	let fits =
		|frame: &Size| *frame == area || has_view && (is_stretched || has_same_ratio(*frame, area));

	if !state.redraw && image.frame.as_ref().is_some_and(fits) {
		return None;
	}

	// 一度表示した子には以前の枠が残る。親が隠れていれば再表示まで描き直す印を残す。
	if (node.style.text.hidden && !is_native_icon(tree, id)) || !is_laid_out(tree, id) {
		return None;
	}

	// 元の大きさを優先し、同じ絵柄を使い回しやすくする。
	Some(image.size.filter(fits).unwrap_or(area))
}

/// 縦横の比が、見分けられないほど近いかを返す。
fn has_same_ratio(a: Size, b: Size) -> bool {
	const TOLERANCE: f32 = 1e-3;

	let (across, down) = (a.width * b.height, a.height * b.width);

	(across - down).abs() <= across * TOLERANCE
}

/// `svg` の中身を、`size` の大きさの文書にまとめる。
fn document(tree: &Tree, node: &Node, viewport: &Viewport, size: Size) -> Option<Document> {
	let element = node.element()?;
	let view = view_box(element);
	let writer = Writer {
		tree,
		style: &node.style,
		viewport,
		view: view.map_or(size, |view| Size {
			width: view[2],
			height: view[3],
		}),
	};
	let mut attributes = writer.attributes(element);
	let mut content = String::new();

	// `width` などは決めた大きさで書き、ほかの指定は重ねない。
	for name in ["width", "height", "x", "y", "color"] {
		attributes.remove(name);
	}

	// CSSで書いた値は要素全体に効くので、同じ名前の属性を重ねない。
	for (name, _) in declarations(element.text("style").unwrap_or_default()) {
		if matches!(name, "opacity" | "transform") {
			attributes.remove(name);
		}
	}

	writer.children(node, element, 0, &mut content);

	// HTMLでは、一番外側の `transform` は中央を基準にする。
	if let Some(transform) = attributes.remove("transform") {
		let [x, y, width, height] = view.unwrap_or([0.0, 0.0, size.width, size.height]);
		let (x, y) = (x + width / 2.0, y + height / 2.0);

		content = format!(
			"<g transform=\"translate({x} {y}) {} translate({} {})\">{content}</g>",
			escape(&transform),
			-x,
			-y,
		);
	}

	let mut markup = format!(
		"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" color=\"{}\"",
		size.width,
		size.height,
		hex(writer.own_color(element)),
	);

	write_attributes(&attributes, &mut markup);
	let _ = write!(markup, ">{content}</svg>");

	Some(Document {
		markup,
		frame: size,
	})
}

/// 直下の `title` 要素の文を返す。
fn title(tree: &Tree, node: &Node) -> Option<String> {
	let title = (node.children.iter())
		.filter_map(|child| tree.get(*child))
		.find(|child| child.tag() == "title")?;
	let text: String = (title.children.iter())
		.filter_map(|child| match &tree.get(*child)?.content {
			Content::Text(text) => Some(text.as_str()),
			Content::Element(_) => None,
		})
		.collect();

	(!text.trim().is_empty()).then(|| text.trim().to_owned())
}

/// `viewBox` の4つの数を読む。大きさが正でなければ使わない。
fn view_box(element: &ElementData) -> Option<[f32; 4]> {
	let numbers: Vec<f32> = element
		.text("viewBox")?
		.split([' ', ',', '\t', '\n'])
		.filter(|part| !part.is_empty())
		.map(|part| part.parse().ok())
		.collect::<Option<_>>()?;
	let view: [f32; 4] = numbers.try_into().ok()?;
	let valid = view.iter().all(|value| value.is_finite()) && view[2] > 0.0 && view[3] > 0.0;

	valid.then_some(view)
}

/// CSSで大きさを決めないときの大きさ。足りない辺は `viewBox` の比から求める。
fn natural_size(element: &ElementData, view: Option<[f32; 4]>, font_size: f32) -> Option<Size> {
	let width = length(element.props.get("width"), font_size);
	let height = length(element.props.get("height"), font_size);
	let ratio = view.map(|view| view[2] / view[3]);
	let (width, height) = match (width, height, view) {
		(Some(width), Some(height), _) => (width, height),
		(Some(width), None, _) => (width, width / ratio.unwrap_or(1.0)),
		(None, Some(height), _) => (height * ratio.unwrap_or(1.0), height),
		(None, None, Some(view)) => (view[2], view[3]),
		(None, None, None) => DEFAULT_SIZE,
	};
	let valid = |value: f32| value.is_finite() && value > 0.0;

	(valid(width) && valid(height)).then_some(Size { width, height })
}

/// 属性の長さをpxにする。割合は親の大きさが必要なので使わない。
fn length(value: Option<&Value>, font_size: f32) -> Option<f32> {
	/// `rem` の基準。
	const ROOT_FONT_SIZE: f32 = 16.0;

	let text = match value? {
		Value::Number(number) => return number.as_f64().map(|number| number as f32),
		Value::String(text) => text.trim(),
		_ => return None,
	};
	let (number, unit) = [
		("rem", ROOT_FONT_SIZE),
		("em", font_size),
		("px", 1.0),
		("", 1.0),
	]
	.into_iter()
	.find_map(|(suffix, unit)| Some((text.strip_suffix(suffix)?, unit)))?;

	number
		.trim()
		.parse::<f32>()
		.ok()
		.map(|number| number * unit)
}

/// 要素を文書の文字列にする道具。
struct Writer<'a> {
	tree: &'a Tree,
	/// 一番外側の `svg` のスタイル。CSSの変数を引くのに使う。
	style: &'a Style,
	viewport: &'a Viewport,
	/// 中の座標での、一番外側の `svg` の大きさ。変形の割合の基準になる。
	view: Size,
}

impl Writer<'_> {
	/// `currentColor` が指す色。`color` 属性があればCSSより優先する。
	fn own_color(&self, element: &ElementData) -> Color {
		let given = element.text("color").map(str::trim);

		match given {
			Some(value) if !value.is_empty() && !value.eq_ignore_ascii_case("currentcolor") => {
				self.css_color(value)
			}
			_ => self.style.text.font.color,
		}
	}

	/// CSSの色を読む。読めなければ、文字の色にする。
	fn css_color(&self, value: &str) -> Color {
		let current = self.style.text.font.color;

		match self.tokens(value).as_deref() {
			Some([token]) => value::color(token, current).unwrap_or(current),
			_ => current,
		}
	}

	/// 変数を展開した字句にする。
	fn tokens(&self, value: &str) -> Option<Vec<Tok>> {
		expand_vars(&tokenize(value)?, &self.style.text.vars)
	}

	/// 子の要素を順に書く。文字列で渡された中身は、その後ろに加える。
	fn children(&self, node: &Node, element: &ElementData, depth: usize, out: &mut String) {
		if depth < MAX_DEPTH {
			for child in &node.children {
				if let Some(child) = self.tree.get(*child) {
					self.node(child, node.tag(), depth + 1, out);
				}
			}
		}

		let raw = ["innerHTML", "dangerouslySetInnerHTML"];

		if let Some(text) = raw.iter().find_map(|name| element.text(name)) {
			out.push_str(text);
		}
	}

	/// 1つのノードを書く。`svg` の外の部品と、読み上げ用の文は省く。
	fn node(&self, node: &Node, parent: &str, depth: usize, out: &mut String) {
		let element = match &node.content {
			Content::Text(text) if matches!(parent, "text" | "tspan") => {
				return out.push_str(&escape(text));
			}
			Content::Text(_) => return,
			Content::Element(element) => element,
		};
		let tag = &*element.tag;

		if !(is_part(tag) || tag == "text") || matches!(tag, "title" | "desc") {
			return;
		}

		let _ = write!(out, "<{tag}");

		write_attributes(&self.inner_attributes(element), out);
		out.push('>');
		self.children(node, element, depth, out);
		let _ = write!(out, "</{tag}>");
	}

	/// 属性を集める。同じ文書が同じ文字列になるように、名前の順に並べる。
	fn attributes(&self, element: &ElementData) -> BTreeMap<String, String> {
		let mut found = BTreeMap::new();

		for (name, value) in element.props.iter() {
			let Some(name) = attribute_name(name) else {
				continue;
			};
			let value = match value {
				Value::String(text) => text.clone(),
				Value::Number(number) => number.to_string(),
				_ => continue,
			};

			if let Some(value) = self.value(&name, &value) {
				found.insert(name, value);
			}
		}

		// `style` の塗りと線は、同じ名前の属性より優先する。
		for (name, value) in declarations(element.text("style").unwrap_or_default()) {
			if PRESENTATION.contains(&name)
				&& let Some(value) = self.value(name, value)
			{
				found.insert(name.to_owned(), value);
			}
		}

		found
	}

	/// 中の要素の属性を集める。共通のCSSが扱わないので、`style` の不透明度や変形も加える。
	fn inner_attributes(&self, element: &ElementData) -> BTreeMap<String, String> {
		let mut found = self.attributes(element);
		let style = element.text("style").unwrap_or_default();

		for (name, value) in declarations(style) {
			if INNER_STYLE.contains(&name)
				&& let Some(value) = self.value(name, value)
			{
				found.insert(name.to_owned(), value);
			}
		}

		self.transform(style, &mut found);
		found
	}

	/// `style` の変形を、`transform` 属性に直す。長さは座標の単位、割合は外側の `svg` に対する値になる。
	fn transform(&self, text: &str, attributes: &mut BTreeMap<String, String>) {
		let mut style = Style::inherit(self.style);
		let mut is_replaced = false;
		let mut has_other = false;

		let around = Around {
			parent: self.style,
			root_font_size: None,
			viewport: self.viewport,
			query: Size {
				width: self.viewport.width,
				height: self.viewport.height,
			},
			origins: None,
		};

		// `svg` の中では、左上が変形の基準になる。
		style.paint.origin = [Length::ZERO; 2];

		for (name, value) in declarations(text).filter(|(name, _)| TRANSFORMS.contains(name)) {
			let (declarations, _) = parse_inline(&format!("{name}: {value}"));

			for declaration in declarations.iter() {
				apply_one(&mut style, declaration, around);
				is_replaced |= name == "transform";
				has_other = true;
			}
		}

		if !has_other {
			return;
		}

		let (width, height) = (self.view.width, self.view.height);
		// 中の図形には奥行きがない。ブラウザーと同じように、奥行きのある変形は平らにつぶす。
		let matrix = style.paint.space(width, height).0;
		let [a, b, c, d, e, f] = [0, 1, 4, 5, 12, 13].map(|at| matrix[at]);
		let mut value = format!("matrix({a} {b} {c} {d} {e} {f})");
		let given = attributes.remove("transform").filter(|_| !is_replaced);

		// `rotate` などの指定だけなら、属性の変形も内側に残す。
		if let Some(given) = given {
			value = format!("{value} {given}");
		}

		attributes.remove("transform-origin");
		attributes.insert("transform".to_owned(), value);
	}

	/// SVGの処理が読めない、CSSの変数や新しい色の書き方を、普通の値に直す。使えない値は `None`。
	fn value(&self, name: &str, value: &str) -> Option<String> {
		if COLORS.contains(&name) {
			return paint_text(&self.tokens(value)?, self.style.text.font.color);
		}

		if !value.contains("var(") {
			return Some(value.to_owned());
		}

		let parts: Option<Vec<String>> = self.tokens(value)?.iter().map(plain_token).collect();

		parts.map(|parts| parts.join(" "))
	}
}

/// 文書に書く属性名にする。画面の部品としての属性は `None`。
fn attribute_name(name: &str) -> Option<String> {
	let is_valid = name.starts_with(|c: char| c.is_ascii_alphabetic())
		&& name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
	let is_ours = name.starts_with("aria-")
		|| name.starts_with("data-")
		|| name.starts_with("ruvo")
		|| name.starts_with("xmlns")
		|| matches!(
			name,
			"class"
				| "style"
				| "title"
				| "role"
				| "version"
				| "disabled"
				| "innerHTML"
				| "dangerouslySetInnerHTML"
		);

	// 名前空間の宣言が要らない新しい書き方にそろえる。
	if matches!(name, "xlinkHref" | "xlink:href") {
		return Some("href".to_owned());
	}

	if !is_valid || is_ours {
		return None;
	}

	let mut hyphenated = String::new();

	for c in name.chars() {
		if c.is_ascii_uppercase() {
			hyphenated.push('-');
		}

		hyphenated.push(c.to_ascii_lowercase());
	}

	let is_hyphenated =
		PRESENTATION.contains(&hyphenated.as_str()) || hyphenated == "transform-origin";

	// `viewBox` や `gradientUnits` は、もともと大文字を含む名前。
	Some(match is_hyphenated {
		true => hyphenated,
		false => name.to_owned(),
	})
}

/// 属性を書く。
fn write_attributes(attributes: &BTreeMap<String, String>, out: &mut String) {
	for (name, value) in attributes {
		let _ = write!(out, " {name}=\"{}\"", escape(value));
	}
}

/// XMLの特別な文字を置き換える。
fn escape(text: &str) -> String {
	text.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
		.replace('"', "&quot;")
}

/// 色を `#rrggbbaa` にする。
fn hex(color: Color) -> String {
	let [r, g, b, a] = color.to_rgba8();

	format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}
