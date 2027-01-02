//! 要素の大きさと位置を決める。
//!
//! `display` ごとの並べ方は `flex` と `grid`、文章の回り込みは `flex/float`、並びから外れた要素は `absolute` が受け持つ。
//! 幅は、必ず先に決めてから高さを計算する。幅が中身で決まる要素は、`intrinsic` で最小と最大の
//! 幅を求める。結果は要素ごとに覚え、変わっていない部分木は計算し直さない。

mod absolute;
mod flex;
mod grid;
mod intrinsic;

use std::rc::Rc;

use ruvo_platform::{NodeId, TextSystem, Viewport};
use serde_json::Value;

pub use self::grid::{GridLines, Inherited};
use self::intrinsic::Fit;
use crate::css::style::{ContainerType, Display, LayoutStyle, Position, Style};
use crate::css::value::Length;
use crate::overflow::Bounds;
use crate::text::build_items;
use crate::tree::Tree;

/// `rows` のない複数行の入力欄の行数。
const DEFAULT_ROWS: f64 = 2.0;

/// 配置の単位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Item {
	Node(NodeId),
	/// 親が持つ段落の番号。
	Run(usize),
}

/// 親が決めた条件。大きさは余白と枠線を含む。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Constraint {
	width: f32,
	/// `None` は中身に合わせる。
	height: Option<f32>,
	min_height: f32,
	max_height: f32,
	/// 割合で書かれた余白の基準になる、親の幅。
	basis: f32,
	/// `aspect-ratio` を使わず、中身だけで高さを決める。
	natural: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Output {
	height: f32,
	/// 1行目の基線の、上端からの距離。
	baseline: f32,
}

/// 以前の計算の結果。
#[derive(Default)]
pub struct LayoutCache {
	/// 子を配置の単位に分けたもの。文字や子が変わるまで使える。
	pub items: Option<Rc<[Item]>>,
	/// 独自の箱を持たない文字列や、まだ配置していない要素には確保しない。
	sizes: Option<Box<Sizes>>,
}

/// 要素の大きさを調べたときの結果。
#[derive(Default)]
struct Sizes {
	min_width: Option<f32>,
	max_width: Option<f32>,
	/// 決まった高さから求めた、中身の幅。並びは種類、高さ、幅。
	widths: Vec<(Fit, f32, f32)>,
	/// 決まった高さを使う子孫があるか。
	uses_height: Option<bool>,
	/// 外側の要素と回り込みを共有する範囲に、浮動要素があるか。
	holds_float: Option<bool>,
	/// 子の位置に反映されている計算。
	current: Option<(Constraint, Output)>,
	/// 高さだけを知るために行った計算。
	measured: Vec<(Constraint, Output)>,
}

/// 余白と枠線の幅。並びは上、右、下、左。
#[derive(Debug, Clone, Copy)]
struct Edges {
	padding: [f32; 4],
	border: [f32; 4],
}

/// 1回の配置で使う道具。
struct Layouter<'a> {
	tree: &'a mut Tree,
	text: &'a mut dyn TextSystem,
}

impl LayoutCache {
	/// メモリ警告時も今の配置と子の並びを残し、ほかの条件で測った履歴だけを手放す。
	pub fn release_spare_memory(&mut self) {
		if let Some(sizes) = &mut self.sizes {
			sizes.widths = Vec::new();
			sizes.measured = Vec::new();
		}
	}

	/// 大きさに関する結果を捨てる。
	pub fn clear(&mut self) {
		if let Some(sizes) = &mut self.sizes {
			**sizes = Sizes::default();
		}
	}
}

impl Edges {
	/// 割合を `basis` で解いて作る。
	fn new(style: &LayoutStyle, basis: f32) -> Self {
		Self {
			padding: style.padding.map(|length| length.resolve(basis).max(0.0)),
			border: style.border,
		}
	}

	/// 1辺の余白と枠線の合計を返す。
	fn side(&self, side: usize) -> f32 {
		self.padding[side] + self.border[side]
	}

	/// 横の合計を返す。
	fn x(&self) -> f32 {
		self.side(1) + self.side(3)
	}

	/// 縦の合計を返す。
	fn y(&self) -> f32 {
		self.side(0) + self.side(2)
	}
}

/// 高さの計算の目的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
	/// `aspect-ratio` を使わない、中身だけの高さを調べる。
	Natural,
	/// 高さを調べる。
	Measure,
	/// 結果を画面に出す。
	Place,
}

/// 縦横比 `ratio` から、もう一方の軸の大きさを求める。`size` は余白と枠線を含み、`edges` は
/// `size` の軸、求める軸の順の余白と枠線の合計。`to_width` なら高さから幅を求める。
/// 画像の元の大きさから求めた比率は、中身の大きさの比率なので `border_box` を `false` にする。
fn ratio_size(size: f32, ratio: f32, to_width: bool, border_box: bool, edges: [f32; 2]) -> f32 {
	let convert = |size: f32| if to_width { size * ratio } else { size / ratio };

	if border_box {
		convert(size).max(edges[1])
	} else {
		convert((size - edges[0]).max(0.0)) + edges[1]
	}
}

/// 高さと縦横比 `ratio` から幅を求める。大きさは余白と枠線を含む。
fn ratio_width(style: &LayoutStyle, ratio: f32, height: f32, edges: [f32; 2]) -> f32 {
	let border_box = style.border_box && style.aspect_ratio.is_some();

	ratio_size(height, ratio, true, border_box, [edges[1], edges[0]])
}

/// 指定された長さを、余白と枠線を含む大きさにする。
fn outer_size(
	length: Option<Length>,
	base: Option<f32>,
	border_box: bool,
	edges: f32,
) -> Option<f32> {
	let size = length?.resolve_maybe(base)?;

	Some(if border_box {
		size.max(edges)
	} else {
		size.max(0.0) + edges
	})
}

/// 画面全体を配置する。
pub fn layout(tree: &mut Tree, text: &mut dyn TextSystem, viewport: &Viewport) {
	tree.rows.clear();
	tree.layer_order.clear();
	tree.needs_layout = false;
	let Some(root) = tree.root else {
		return;
	};
	let mut layouter = Layouter { tree, text };

	layouter.place(
		root,
		Constraint {
			width: viewport.width,
			height: Some(viewport.height),
			min_height: 0.0,
			max_height: f32::INFINITY,
			basis: viewport.width,
			natural: false,
		},
	);
	let rect = &mut layouter.node(root).layout.rect;

	(rect.x, rect.y) = (0.0, 0.0);
	(rect.width, rect.height) = (viewport.width, viewport.height);
	layouter.place_out_of_flow(viewport);
}

impl Layouter<'_> {
	/// 要素を返す。配置中に要素は消えない。
	fn node(&mut self, id: NodeId) -> &mut crate::tree::Node {
		self.tree.nodes.get_mut(&id).expect("配置中の要素は残る")
	}

	/// 大きさを調べる要素にだけ、計算結果の置き場を作る。
	fn sizes(&mut self, id: NodeId) -> &mut Sizes {
		self.node(id).layout.cache.sizes.get_or_insert_default()
	}

	/// いま見せるスタイルを返す。
	fn style(&self, id: NodeId) -> Rc<Style> {
		self.tree.nodes[&id].style.clone()
	}

	/// 子を分けた結果を返す。
	fn items(&mut self, id: NodeId) -> Rc<[Item]> {
		if let Some(items) = &self.tree.nodes[&id].layout.cache.items {
			return items.clone();
		}

		let (items, runs) = build_items(self.tree, id);
		let items: Rc<[Item]> = items.into();
		let layout = &mut self.node(id).layout;

		layout.cache.items = Some(items.clone());
		layout.runs = runs;
		items
	}

	/// 高さだけを求める。
	fn measure(&mut self, id: NodeId, constraint: Constraint) -> Output {
		let sizes = self.sizes(id);
		let known = sizes.current.iter().chain(&sizes.measured);

		if let Some((_, output)) = known.into_iter().find(|(key, _)| *key == constraint) {
			return *output;
		}

		self.place(id, constraint)
	}

	/// 中身を配置する。最後に呼んだ条件の結果が画面に出る。
	fn place(&mut self, id: NodeId, constraint: Constraint) -> Output {
		if let Some((key, output)) = self.sizes(id).current
			&& key == constraint
		{
			return output;
		}

		let style = self.style(id);
		let edges = Edges::new(&style.layout, constraint.basis);

		if let Some(height) = self.ratio_height(id, &style.layout, constraint, &edges) {
			let output = self.place(
				id,
				Constraint {
					height: Some(height),
					..constraint
				},
			);

			self.remember(id, constraint, output);
			return output;
		}

		self.node(id).layout.padding = edges.padding;
		let output = match self.leaf_height(id, &style, constraint, &edges) {
			Some(height) => {
				let height = constraint
					.height
					.unwrap_or(height + edges.y())
					.clamp(constraint.min_height, constraint.max_height);
				let content = self.editor_height(id, &style, constraint, &edges);

				self.node(id).layout.flow = Bounds {
					left: edges.side(3),
					top: edges.side(0),
					right: constraint.width - edges.side(1),
					bottom: content + edges.side(0),
				};
				let baseline = height - edges.side(2);

				Output { height, baseline }
			}
			None if style.layout.display == Display::Grid => {
				self.grid(id, &style.layout, constraint, &edges)
			}
			None if self.holds_float(id) => self.float_root(id, &style, constraint, &edges),
			None => self.flex(id, &style, constraint, &edges),
		};

		// 高さも調べるコンテナは、中身がないものとして高さを決める。
		if style.text.rtl {
			self.mirror(id, &edges, constraint.width);
		}

		let output = if style.layout.container == ContainerType::Size && constraint.height.is_none()
		{
			let height = (edges.y()).clamp(constraint.min_height, constraint.max_height);

			Output {
				height,
				baseline: height,
			}
		} else {
			output
		};

		// 今の条件は current にあれば足りる。別の条件で置き直したときだけ履歴に移す。
		if let Some((key, previous)) = self.sizes(id).current.replace((constraint, output)) {
			self.remember(id, key, previous);
		}
		output
	}

	/// 計算の結果を、高さだけを知りたいときのために覚える。
	fn remember(&mut self, id: NodeId, constraint: Constraint, output: Output) {
		let cache = self.sizes(id);

		if cache.measured.len() == 4 {
			cache.measured.remove(0);
		}

		if cache.measured.is_empty() {
			cache.measured.reserve_exact(1);
		}

		cache.measured.push((constraint, output));
	}

	/// 高さの指定がなく、幅と `aspect-ratio` で決まる要素の高さを返す。
	/// 画像と svg の比率は `leaf_height` が扱う。
	fn ratio_height(
		&mut self,
		id: NodeId,
		style: &LayoutStyle,
		constraint: Constraint,
		edges: &Edges,
	) -> Option<f32> {
		if constraint.height.is_some() || constraint.natural || self.is_image(id) {
			return None;
		}

		let ratio = style.aspect_ratio?;
		let sides = [edges.x(), edges.y()];
		let height = ratio_size(constraint.width, ratio, false, style.border_box, sides);
		let mut least = constraint.min_height;

		// 最小の指定がなければ、縦横比を守るより中身が収まることを優先する。
		if style.min_height.is_none() && !style.scrolls() {
			let natural = Constraint {
				natural: true,
				..constraint
			};

			least = least.max(self.measure(id, natural).height);
		}

		Some(height.min(constraint.max_height).max(least))
	}

	/// 自分の縦横比を持つ、中身ごと拡大縮小する要素かを返す。
	fn is_image(&self, id: NodeId) -> bool {
		matches!(self.tree.nodes[&id].tag(), "image" | "svg")
	}

	/// 右から左の向きにする。左から右で配置した子を、左右反対の位置へ移す。
	/// 左右の余白は、並べるときに入れ替えてある。`position: relative` の指定はここで補正する。
	fn mirror(&mut self, id: NodeId, edges: &Edges, width: f32) {
		let inner = (width - edges.x()).max(0.0);
		let frame = edges.side(3) - edges.side(1);

		let layout = &mut self.node(id).layout;

		layout.flow = layout.flow.mirror(width + frame);

		for item in self.items(id).iter() {
			match *item {
				Item::Run(index) => {
					let rect = &mut self.node(id).layout.runs[index].rect;

					rect.x = width - rect.x - rect.width + frame;
				}
				Item::Node(child) => {
					let layout = &self.tree.nodes[&child].style.layout;

					if layout.is_out_of_flow() {
						continue;
					}

					let inset = |at: usize| layout.inset[at].map(|value| value.resolve(inner));
					let shifted = match layout.position {
						Position::Relative => inset(3)
							.or_else(|| inset(1).map(|value| -value))
							.unwrap_or(0.0),
						_ => 0.0,
					};
					let correction = frame + 2.0 * shifted;
					let rect = &mut self.node(child).layout.rect;

					rect.x = width - rect.x - rect.width + correction;
				}
			}
		}
	}

	/// 子を持たない要素の、中身の高さを返す。
	fn leaf_height(
		&mut self,
		id: NodeId,
		style: &Style,
		constraint: Constraint,
		edges: &Edges,
	) -> Option<f32> {
		let element = self.tree.nodes[&id].element()?;

		match &*element.tag {
			"input" => Some(self.line_height(style)),
			"textarea" => {
				let rows = element
					.props
					.get("rows")
					.or(element.props.get("numberOfLines"));
				let rows = rows.and_then(Value::as_f64);
				let rows = rows.filter(|rows| *rows >= 1.0).unwrap_or(DEFAULT_ROWS);

				Some(self.line_height(style) * rows as f32)
			}
			"image" | "svg" => {
				let ratio = self.aspect_ratio(id, style)?;

				Some((constraint.width - edges.x()).max(0.0) / ratio)
			}
			_ => None,
		}
	}

	/// 入力欄の文字を並べる幅を決める。複数行の欄なら文字全体の高さを返し、ほかの要素では0を返す。
	fn editor_height(
		&mut self,
		id: NodeId,
		style: &Style,
		constraint: Constraint,
		edges: &Edges,
	) -> f32 {
		let element = self.node(id).element_mut();
		let editor = element.and_then(|element| element.editor.as_deref_mut());
		let Some(editor) = editor else {
			return 0.0;
		};

		editor.width = (constraint.width - edges.x()).max(0.0);

		if !editor.is_multiline() {
			return 0.0;
		}

		let changed = (style.text.transform).apply(editor.text(), true, false);
		let shown = (changed.as_ref()).map_or(editor.text(), |(shown, _)| shown.as_str());
		let (paragraph, width) = editor.paragraph(shown, style);

		self.text.layout(&paragraph, width).size().height
	}

	/// 1行の高さを返す。
	fn line_height(&mut self, style: &Style) -> f32 {
		let paragraph = crate::edit::paragraph("x", style, false);

		self.text.layout(&paragraph, None).size().height
	}

	/// 幅を高さで割った比を返す。画像は元の大きさから求める。
	fn aspect_ratio(&self, id: NodeId, style: &Style) -> Option<f32> {
		style.layout.aspect_ratio.or_else(|| {
			let image = self.tree.nodes[&id].element()?.image.as_ref()?;
			let size = image.size?;

			(size.height > 0.0).then_some(size.width / size.height)
		})
	}

	/// 高さの条件を作る。`parent` は、親の中身の幅と、決まっていれば高さ。
	fn constraint(
		&self,
		style: &LayoutStyle,
		width: f32,
		height: Option<f32>,
		parent: [Option<f32>; 2],
	) -> Constraint {
		let basis = parent[0].unwrap_or(0.0);
		let edges = Edges::new(style, basis).y();
		let limit = |length| outer_size(length, parent[1], style.border_box, edges);
		let min_height = limit(style.min_height).unwrap_or(edges);
		let max_height = limit(style.max_height)
			.unwrap_or(f32::INFINITY)
			.max(min_height);

		Constraint {
			width,
			height,
			min_height,
			max_height,
			basis,
			natural: false,
		}
	}
}
