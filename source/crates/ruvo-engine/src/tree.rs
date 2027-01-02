//! UIツリー。JSの操作を受けて要素を作り、つなぎ、消す。
//!
//! 要素は番号で引く。消えた要素の番号は見つからないだけなので、古い番号が残っていても安全。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use ruvo_platform::{ImageId, NodeId, Point, Rect, Size, VectorImage};
use serde_json::Value;

use crate::css::selector::{Element, OuterNames, Selector, State};
use crate::css::sheet::{Declaration, parse_inline};
use crate::css::style::{ContainerType, Display, Outer, RecentStyles, Style};
use crate::css::token::has_container_unit;
use crate::edit::Editor;
use crate::layout::{GridLines, Inherited, LayoutCache};
use crate::motion::{MotionEvents, NodeMotion};
use crate::overflow::Bounds;
use crate::pseudo;
use crate::selection::Selection;
use crate::sticky::Stuck;
use crate::svg::{self, SvgState};
use crate::text::Run;
use crate::touch::Touch;

mod props;
mod siblings;
use props::Props;
pub(crate) use siblings::SiblingIndex;

/// 1つの要素、または文字列。
pub struct Node {
	pub parent: Option<NodeId>,
	pub children: Vec<NodeId>,
	pub content: Content,
	/// CSSだけで決まるスタイル。
	pub base: Rc<Style>,
	/// 動きを反映した、いま見せるスタイル。
	pub style: Rc<Style>,
	/// 一度でもスタイルを計算したか。最初の計算では遷移を始めない。
	pub styled: bool,
	pub motion: NodeMotion,
	pub layout: NodeLayout,
}

/// 文字列には要素の属性の領域を持たせない。
pub enum Content {
	Text(String),
	Element(Box<ElementData>),
}

/// 要素だけが持つ値。
#[derive(Default)]
pub struct ElementData {
	pub tag: Box<str>,
	pub classes: Box<[Box<str>]>,
	pub props: Props,
	pub inline: Option<Rc<[Declaration]>>,
	/// `svg` の `width` と `height` の属性。アプリの CSS がなければ、要素の大きさになる。
	pub hints: Vec<Declaration>,
	/// `input` と `textarea` の編集状態。
	pub editor: Option<Box<Editor>>,
	/// 画像と SVG だけが読み込みの状態を持つ。
	pub image: Option<Box<ImageState>>,
	/// 触れる操作の受け取り方。指定のある要素だけが持つ。
	pub touch: Option<Box<Touch>>,
	/// `canvas` に描く図形。
	pub drawing: Box<[crate::canvas::Item]>,
	/// `ruvoKeyframes` の `@keyframes`。届いたときに一度だけ読む。
	pub keyframes: Box<[crate::css::sheet::Keyframes]>,
}

/// 画像の読み込み結果を反映する先。背景は同じ URL の複数要素で共有する。
pub enum ImageOwner {
	Node(NodeId),
	Background(Rc<str>),
}

/// 要素か背景が使う画像。
pub struct ImageState {
	pub id: ImageId,
	pub source: String,
	/// 読み込みが終わるまで `None`。
	pub size: Option<Size>,
	/// SVG の描画命令。ほかの形式の画素はホストが持つ。
	pub vector: Option<Rc<VectorImage>>,
	/// ホストが画素を持っていて、いま見せられる画像。差し替えの途中では前の画像を指す。
	pub shown: Option<ImageId>,
	/// `svg` 要素の文書を作ったときの大きさ。中身の枠に合わせるので、`size` とは比が違うことがある。
	pub frame: Option<Size>,
	/// 比の違う枠でも引き伸ばさず、中央に収める SVG ファイルか。
	pub keeps_ratio: bool,
	/// `svg` の中の `title` の文。
	pub title: Option<String>,
}

impl ImageState {
	/// まだ読み込んでいない画像を作る。
	pub fn new(id: ImageId, source: &str) -> Self {
		Self {
			id,
			source: source.to_owned(),
			size: None,
			vector: None,
			shown: None,
			frame: None,
			keeps_ratio: false,
			title: None,
		}
	}

	/// ホストに読み込みを頼んだか。`svg` 要素は、枠が決まるまで頼まない。
	pub fn is_requested(&self) -> bool {
		self.id != 0
	}
}

/// 配置の結果。
#[derive(Default)]
pub struct NodeLayout {
	/// 親の枠の左上を原点とする位置。親のスクロールは含まない。
	pub rect: Rect,
	/// 自分の枠の左上を原点とする、普通の並びの中身の範囲。子の余白を含み、自分の余白は含まない。
	pub flow: Bounds,
	/// 自分の枠の左上を原点とする、スクロールして見せる範囲。逆向きに並べると左や上へ広がる。
	/// スクロールする要素だけが使い、`overflow.rs` が配置の後に決める。
	pub extent: Bounds,
	pub scroll: Point,
	/// 端より先へ引いて、中身をずらした量。スクロールと同じ向きに数える。
	pub shift: Point,
	/// 端より先へ引いて、中身を伸ばした量。
	pub stretch: Point,
	/// 文字の並び。隣り合う文字列を1つの段落にまとめたもの。
	pub runs: Vec<Run>,
	pub cache: LayoutCache,
	/// 余白の計算結果。描画で使う。
	pub padding: [f32; 4],
	/// `@container` の条件に使った、中身の大きさ。コンテナでなければ `None`。
	pub container: Option<Size>,
	/// Grid の線の位置。並びから外れた子を置くのに使う。
	pub grid_lines: Option<Rc<GridLines>>,
	/// 親の Grid と共有する列と行。親が、この要素を調べる前に決める。
	pub shared_tracks: [Option<Rc<Inherited>>; 2],
	/// `position: sticky` でずらした位置。
	pub stuck: Option<Stuck>,
}

impl NodeLayout {
	/// 中身の表示位置を返す。スクロールの位置に、端より先へ引いた分を加える。
	pub fn offset(&self) -> Point {
		Point {
			x: self.scroll.x + self.shift.x,
			y: self.scroll.y + self.shift.y,
		}
	}
}

/// ポインターとフォーカスの状態。
#[derive(Default)]
pub struct Interaction {
	pub hover: Option<NodeId>,
	/// 主ボタンまたは指で押している要素。複数の指で同じ要素を押す場合もある。
	pub active: HashMap<u64, NodeId>,
	pub focus: Option<NodeId>,
	/// キーボードで移したフォーカスか。
	pub focus_visible: bool,
	/// 入力欄の外で選んだ文字。
	pub selection: Option<Selection>,
}

/// スタイルを計算し直す範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
	/// その要素だけ。結果が変わったときだけ、継承する子へ進む。
	Own,
	/// 子孫もすべて。クラスや状態が変わると、子孫のセレクターの結果も変わりうる。
	Subtree,
}

#[derive(Default)]
pub struct Tree {
	pub nodes: Nodes,
	pub root: Option<NodeId>,
	pub interaction: Interaction,
	/// 戻る操作を受ける画面や重ねた部品。後に指定したものほど手前とみなす。
	pub back_targets: Vec<NodeId>,
	/// そのうち、SDK が指の動きで戻すので、OS の端のスワイプを使わない画面。
	pub drag_backs: Vec<NodeId>,
	/// SDK が OS に任せた画面の移り変わり。ホストが次の表示で受け取る。
	pub transition: Option<String>,
	/// フォーカスと読み上げを中に閉じ込める、重ねた部品。
	pub modals: Vec<NodeId>,
	/// フォーカスした要素が消えたときに、代わりを探す範囲。次の確認で使う。
	pub focus_return: Option<NodeId>,
	/// スタイルを計算し直す要素と、その範囲。
	pub restyle: Vec<(NodeId, Reach)>,
	/// 背景の `url()` で使う画像。同じ指定先の要素で共有する。
	pub pictures: BTreeMap<Rc<str>, ImageState>,
	/// 背景で使う画像が、増えたか減ったかもしれないか。
	pub stale_pictures: bool,
	/// 文字の色だけが変わったので、段落の色を合わせる要素。
	pub recolor: BTreeSet<NodeId>,
	/// `position: absolute` と `fixed` の要素。
	pub out_of_flow: BTreeSet<NodeId>,
	/// OS の表示を重ねる候補。表示中か、どのスクロールの中かは使うときに調べる。
	pub surfaces: BTreeSet<NodeId>,
	/// 配置を終え、上から順に並ぶことを確かめた一覧。
	pub rows: BTreeMap<NodeId, crate::paint::rows::Rows>,
	/// 画面と主な一覧の重ね合わせの順序。
	pub layer_order: crate::paint::stacking::LayerOrder,
	/// `float` の要素が、一度でもあったか。なければ、回り込みを調べない。
	pub uses_floats: bool,
	/// `position: sticky` の要素と、ずらした位置を戻していない要素。
	pub sticky: BTreeSet<NodeId>,
	/// 毎フレーム進める、動きの途中の要素。
	pub moving: BTreeSet<NodeId>,
	/// 待ち時間の間だけ見た目の変わらない要素と、動き始める時刻。`moving` とは重ならない。
	pub delayed: BTreeMap<NodeId, ruvo_platform::Time>,
	/// CSS の動きの通知先と、次の描画後に渡す通知。
	pub motion_events: MotionEvents,
	/// 次の配置で並びが確定する行と仮想一覧。再配置の前後で表示位置を合わせる。
	pub reordering: Vec<NodeId>,
	/// 継続中の動きを最後に進めた時刻。
	pub motion_time: Option<ruvo_platform::Time>,
	/// 配置を変えずに変形や位置の基準が変わったので、はみ出しを調べ直すか。
	pub needs_overflow: bool,
	/// 今回の更新が読み上げに影響しない CSS の動きだけで済んでいるか。
	pub visual_only: bool,
	/// 今回の更新で `display: none` でなくなったか、新しく加わった要素。新しく加わったものは
	/// `@container` があるときだけ記録する。自分と中の要素は、値の変化を遷移させない。
	pub revealed: BTreeSet<NodeId>,
	/// `style` 属性に `cqw` などの単位を書いた要素が、これまでにあったか。
	pub has_container_units: bool,
	pub needs_layout: bool,
	/// 配置の結果を `layout` で受け取る要素。
	pub layout_listeners: BTreeSet<NodeId>,
	/// 触れる操作を通す指定が、一度でもあったか。
	pub limits_touch: bool,
	/// `pressin` と `pressout` を受け取る要素が、一度でもあったか。
	pub hears_press: bool,
	/// 指の操作をスクロールより先に受け持ちうる要素が、一度でもあったか。
	pub has_responders: bool,
	/// ホストの縦スクロールと同じ方向に指で引ける要素。行ごとには記録しない。
	pub vertical_drags: BTreeSet<NodeId>,
	/// CSSで読めなかった `style` 属性の説明。
	pub warnings: Vec<String>,
	/// 深すぎる要素があることを、すでに知らせたか。
	warned_too_deep: bool,
	/// `svg` 要素と、最後に描画用に直した内容。
	pub svgs: BTreeMap<NodeId, SvgState>,
	/// 画像番号から要素か背景を引く。SVG の差し替え中は、表示中と読み込み中の両方を持つ。
	pub image_owners: HashMap<ImageId, ImageOwner>,
	/// 使わなくなった画像と、取得の中止に使う元の場所。
	pub released_images: Vec<(ImageId, String)>,
	/// 兄弟の増減で他の要素のスタイルが変わりうるか。
	pub depends_on_siblings: bool,
	/// 値の同じ要素で共有する、最近計算したスタイル。
	pub recent_styles: RecentStyles,
	/// `@container` があるか。
	pub has_containers: bool,
	/// `::before` か `::after` の箱を、これまでに作ったか。
	pub has_generated: bool,
	/// 祖先か兄弟の条件に使う名前。シートを読むまでは分からない。
	pub outer: Option<OuterNames>,
}

/// 属性の変化が、本人と継承だけに影響するかを返す。分からないときは `false`。
fn local_change(
	outer: Option<&OuterNames>,
	has_containers: bool,
	classes: &[Box<str>],
	name: &str,
	value: &str,
) -> bool {
	let Some(outer) = outer.filter(|_| !has_containers) else {
		return false;
	};
	let used = |class: &str| outer.classes.contains(class);

	match name {
		"style" | "aria-hidden" | "ruvoBack" | "ruvoTransition" => !outer.attributes.contains(name),
		"class" => {
			let new: Vec<_> = value.split_whitespace().collect();

			!outer.attributes.contains(name)
				&& (classes.iter()).all(|old| new.contains(&&**old) || !used(old))
				&& new
					.iter()
					.all(|new| classes.iter().any(|old| &**old == *new) || !used(new))
		}
		_ => false,
	}
}

/// 表の空き枠と、拡張時に移す量を小さくする。照合のたびに引くので、番号専用のハッシュを使う。
pub type Nodes = HashMap<NodeId, Box<Node>, BuildHasherDefault<IdHasher>>;

/// 番号1つを掛け算で散らすハッシュ。番号を決めるのはアプリ自身の JS なので、衝突攻撃は考えない。
#[derive(Default)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
	/// 散らした値を返す。
	fn finish(&self) -> u64 {
		self.0
	}

	/// 番号以外の値も受け付ける。
	fn write(&mut self, bytes: &[u8]) {
		for byte in bytes {
			self.write_u64(u64::from(*byte));
		}
	}

	/// 番号を混ぜる。上位の偏りを下位にも回すので、回転する。
	fn write_u64(&mut self, value: u64) {
		self.0 = (self.0 ^ value)
			.wrapping_mul(0x9e37_79b9_7f4a_7c15)
			.rotate_left(26);
	}
}

/// 照合に使う要素への参照。
#[derive(Clone, Copy)]
pub struct ElementRef<'a> {
	pub index: &'a SiblingIndex,
	pub tree: &'a Tree,
	pub id: NodeId,
}

impl Node {
	/// 仮想一覧が位置の変化だけを動かす行か。行の中身の変形とは区別する。
	pub(crate) fn is_layout_row(&self) -> bool {
		self.element()
			.is_some_and(|element| element.props.contains_key("ruvoLayoutIndex"))
	}

	/// 新しいノードを作る。
	pub(crate) fn new(content: Content) -> Self {
		Self {
			parent: None,
			children: Vec::new(),
			content,
			// 文字列は計算しないので、初期値を持ち続ける。要素ごとに確保しない。
			base: Style::initial(),
			style: Style::initial(),
			styled: false,
			motion: NodeMotion::default(),
			layout: NodeLayout::default(),
		}
	}

	/// 要素なら、その値を返す。
	pub fn element(&self) -> Option<&ElementData> {
		match &self.content {
			Content::Element(element) => Some(element),
			Content::Text(_) => None,
		}
	}

	/// 要素なら、その値を変更できる形で返す。
	pub fn element_mut(&mut self) -> Option<&mut ElementData> {
		match &mut self.content {
			Content::Element(element) => Some(element),
			Content::Text(_) => None,
		}
	}

	/// タグ名を返す。文字列は空文字列になる。
	pub fn tag(&self) -> &str {
		self.element().map_or("", |element| &element.tag)
	}

	/// 文字を編集できる要素かを返す。
	pub fn is_text_field(&self) -> bool {
		self.element()
			.is_some_and(|element| element.editor.is_some())
	}

	/// 外側の段落の一部になりうるかを返す。実際になるかは、親と子孫にもよる。
	pub fn may_join_run(&self) -> bool {
		let layout = &self.style.layout;

		self.tag() == "text" || layout.outer == Outer::Inline || layout.display == Display::Contents
	}

	/// 操作できない指定があるかを返す。
	pub fn is_disabled(&self) -> bool {
		self.element()
			.is_some_and(|element| element.flag("disabled"))
	}
}

impl ElementData {
	/// 子を画面に直接描かず、絵柄として OS の部品に渡すかを返す。
	pub(crate) fn uses_icon_slots(&self) -> bool {
		&*self.tag == "native" && self.text("view") == Some("tabBar")
	}

	/// OS の表示を重ねる種類か、そうする属性を持っているかを返す。
	fn has_surface(&self) -> bool {
		matches!(&*self.tag, "video" | "native")
			|| self.text("data-glass").is_some()
			|| self.text("data-control").is_some()
	}

	/// 属性が真かを返す。
	pub fn flag(&self, name: &str) -> bool {
		match self.props.get(name) {
			Some(Value::Bool(value)) => *value,
			Some(Value::String(value)) => value != "false",
			_ => false,
		}
	}

	/// 属性の文字列を返す。
	pub fn text(&self, name: &str) -> Option<&str> {
		self.props.get(name)?.as_str()
	}
}

impl Tree {
	/// メモリ警告のときだけ、利用率が低い表の余白と使い終えた作業領域を手放す。
	pub fn release_spare_memory(&mut self) {
		self.layer_order.clear();
		// 再確保時は一時的に新旧の表が要る。小さな表や使用中の大きな表はそのまま残す。
		if self.nodes.capacity() > 256 && self.nodes.len() <= self.nodes.capacity() / 4 {
			self.nodes.shrink_to_fit();
		}

		for node in self.nodes.values_mut() {
			node.layout.cache.release_spare_memory();
			node.motion.release_spare_memory();

			// 隠した親は再配置まで古い段落を持つ。作り直す印のあるものは使わない。
			if node.layout.cache.items.is_none() {
				node.layout.runs = Vec::new();
			} else {
				for run in &mut node.layout.runs {
					run.release_spare_memory();
				}
			}

			// 頻繁に更新する短い文字列には、次の書き換えに使える容量を残す。
			if let Content::Text(text) = &mut node.content
				&& text.capacity() >= 64 * 1024
				&& text.len() <= text.capacity() / 4
			{
				text.shrink_to_fit();
			}
		}

		self.restyle.shrink_to_fit();
		self.image_owners.shrink_to_fit();
	}

	/// 要素を返す。
	pub fn get(&self, id: NodeId) -> Option<&Node> {
		self.nodes.get(&id).map(Box::as_ref)
	}

	/// 要素を変更できる形で返す。
	pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
		self.nodes.get_mut(&id).map(Box::as_mut)
	}

	/// 自分から根までの番号を順に返す。
	pub fn path(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
		let start = self.get(id).map(|_| id);

		std::iter::successors(start, |id| self.get(*id)?.parent)
	}

	/// 画面の根か、その子孫かを返す。根がほかの要素の中へ移されていても、根から内側だけを見せる。
	pub fn is_shown(&self, id: NodeId) -> bool {
		self.root
			.is_some_and(|root| self.path(id).any(|node| node == root))
	}

	/// 要素を作る。
	pub fn create(&mut self, id: NodeId, tag: &str) {
		if tag == "svg" && id != 0 && !self.nodes.contains_key(&id) {
			self.svgs.insert(id, SvgState::new());
		}

		let editor = match tag {
			"input" => Some(Box::default()),
			"textarea" => Some(Box::new(Editor::multiline())),
			_ => None,
		};

		self.add(
			id,
			Content::Element(Box::new(ElementData {
				tag: tag.into(),
				editor,
				..Default::default()
			})),
		);
	}

	/// 文字列を作る。
	pub fn create_text(&mut self, id: NodeId, text: &str) {
		self.add(id, Content::Text(text.to_owned()));
	}

	/// ノードを加える。番号 `0` はアプリ全体を表し、大きな番号は擬似要素が使うので使えない。
	fn add(&mut self, id: NodeId, content: Content) {
		if id != 0 && !pseudo::is_generated(id) && !self.nodes.contains_key(&id) {
			if matches!(&content, Content::Element(element) if element.has_surface()) {
				self.surfaces.insert(id);
			}

			self.nodes.insert(id, Box::new(Node::new(content)));
		}
	}

	/// 文字列を変える。
	pub fn set_text(&mut self, id: NodeId, text: &str) {
		if let Some(Node {
			content: Content::Text(current),
			..
		}) = self.get_mut(id)
		{
			text.clone_into(current);
			self.invalidate_runs(id);
			self.touch_svg(id);
		}
	}

	/// `defaultValue` を、画面に置く前の欄の最初の文字にする。`value` があれば使わない。
	fn set_default_value(&mut self, id: NodeId, value: &Value) {
		let Some(node) = self.nodes.get_mut(&id).filter(|node| node.parent.is_none()) else {
			return;
		};
		let Some(element) = node.element_mut() else {
			return;
		};

		if element.props.contains_key("value") {
			return;
		}

		if let Some(editor) = &mut element.editor {
			match value {
				Value::String(text) => editor.set_text(text),
				Value::Number(number) => editor.set_text(&number.to_string()),
				_ => {}
			}
		}
	}

	/// 属性を変える。`null` は削除する。
	pub fn set_prop(&mut self, id: NodeId, name: &str, value: &Value) {
		// 並べ替えの確定は1回だけの通知なので、要素の属性には残さない。
		if name == "ruvoReorder" {
			if value.as_bool() == Some(true) {
				self.reordering.push(id);
			}
			return;
		}

		if name == "defaultValue" {
			self.set_default_value(id, value);
		}

		let Some(element) = self.nodes.get_mut(&id).and_then(|node| node.element_mut()) else {
			return;
		};

		if self.motion_events.set_prop(id, element, name, value) {
			return;
		}

		// 同じキーで残った行の番号が変わったときだけ、次の配置の前後を比較する。
		// 初回の表示、画面外からの追加、計測やスクロールだけの更新では開始しない。
		if name == "ruvoLayoutIndex" {
			if value.is_number() {
				if element.props.get(name).is_some_and(|old| old != value) {
					self.reordering.push(id);
				}
				element.props.insert(name, value.clone());
			} else {
				element.props.remove(name);
			}
			return;
		}

		// 操作の受け渡しにだけ使い、スタイルや配置の再計算は起こさない。
		if name == "ruvoVerticalDrag" {
			if value.as_bool() == Some(true) {
				self.vertical_drags.insert(id);
			} else {
				self.vertical_drags.remove(&id);
			}
			return;
		}
		let text = value.as_str().unwrap_or_default();

		// 図形はスタイルにも配置にも影響しない。大きくなりうるので、元の文字列は残さない。
		if name == "commands" && &*element.tag == "canvas" {
			let (drawing, problem) = match value.is_null() {
				true => Default::default(),
				false => crate::canvas::read(text),
			};

			element.drawing = drawing.into_boxed_slice();
			self.warnings.extend(problem);
			return;
		}

		let is_multiline = (element.editor.as_ref()).is_some_and(|editor| editor.is_multiline());

		// クラスを差し替える前に、他の要素に影響するかを調べる。
		let local = local_change(
			self.outer.as_ref(),
			self.has_containers,
			&element.classes,
			name,
			text,
		);

		match name {
			"data-ruvo-modal" => {
				self.modals.retain(|target| *target != id);

				if value.as_bool() == Some(true) {
					self.modals.push(id);
				}
			}
			"class" => element.classes = text.split_whitespace().map(Box::from).collect(),
			"ruvoBack" => {
				self.back_targets.retain(|target| *target != id);
				self.drag_backs.retain(|target| *target != id);

				if value.as_str() == Some("drag") {
					self.drag_backs.push(id);
					self.back_targets.push(id);
				} else if value.as_bool() == Some(true) {
					self.back_targets.push(id);
				}
			}
			"ruvoKeyframes" => {
				element.keyframes = crate::css::sheet::parse_sheet(text)
					.keyframes
					.into_boxed_slice();
			}
			"ruvoTransition" => {
				if let Some(kind) = value.as_str() {
					self.transition = Some(kind.to_owned());
				}
			}
			// 図形の `style` は塗りと線の指定なので、文書を作るときに読む。
			"style" if &*element.tag != "svg" && svg::is_part(&element.tag) => {
				self.warnings.extend(svg::style_warnings(text));
			}
			"style" => {
				let layout = (&*element.tag == "svg").then(|| svg::layout_style(text));
				let (declarations, warnings) = parse_inline(layout.as_deref().unwrap_or(text));

				self.has_container_units |=
					(declarations.iter()).any(|item| has_container_unit(&item.value));
				element.inline = (!declarations.is_empty()).then_some(declarations);
				self.warnings.extend(
					warnings
						.into_iter()
						.map(|w| format!("style: {}", w.message)),
				);
			}
			"width" | "height" if &*element.tag == "svg" => {
				element.hints.retain(|hint| &*hint.name != name);
				element.hints.extend(svg::size_hint(name, value));
			}
			"value" => {
				if let Some(editor) = &mut element.editor {
					editor.set_text(text);
					select_range(editor, element.props.get("selection"));
				}
			}
			"selection" => {
				if let Some(editor) = &mut element.editor {
					select_range(editor, Some(value));
				}
			}
			"maxLength" => {
				if let Some(editor) = &mut element.editor {
					editor.max_length = value.as_u64().and_then(|max| usize::try_from(max).ok());
				}
			}
			"type" | "secureTextEntry" if text == "password" || value.as_bool() == Some(true) => {
				// 隠す前に打った文字も残さない。
				if let Some(editor) = &mut element.editor {
					editor.forget_history();
				}
			}
			_ => {}
		}

		if matches!(
			name,
			"pointerEvents" | "hitSlop" | "pressRetentionOffset" | "delayLongPress"
		) {
			element.touch.get_or_insert_default().set(name, value);
			self.limits_touch |= name == "pointerEvents";
			// 配置を変えずに当たり判定だけが行の外へ広がることがある。
			self.check_row(id, None);
			return;
		}

		match name {
			"onLayout" if value.is_null() => {
				self.layout_listeners.remove(&id);
			}
			"onLayout" => {
				self.layout_listeners.insert(id);
			}
			"onPressIn" | "onPressOut" => self.hears_press = true,
			_ if name.starts_with("on") && name.contains("ShouldSetResponder") => {
				self.has_responders = true;
			}
			_ => {}
		}

		match value.is_null() {
			true => element.props.remove(name),
			false => element.props.insert(name, value.clone()),
		};

		if matches!(name, "data-control" | "data-glass-container") {
			self.layer_order.clear();
		}

		if matches!(name, "data-glass" | "data-control") {
			if element.has_surface() {
				self.surfaces.insert(id);
			} else {
				self.surfaces.remove(&id);
			}
		}

		let flag = |name| element.props.get(name).and_then(Value::as_bool);
		let locked = flag("readOnly") == Some(true) || flag("editable") == Some(false);

		if let Some(editor) = &mut element.editor {
			editor.read_only = locked;
		}

		if matches!(&*element.tag, "text" | "input" | "textarea") {
			element.hints = crate::hints::style_hints(element);
		}

		// 重ねる種類やタップ範囲は、スタイルの再計算を待たずに変わる。
		self.check_row(id, None);
		self.touch_svg(id);

		// 他の要素の条件に使わない変化は、自分から計算し直し、継承する値が変わった子へだけ進む。
		match local {
			true => self.restyle.push((id, Reach::Own)),
			false => self.mark_restyle(id),
		}

		// 複数行の欄では、文字と行数で中身の高さが変わる。
		if name == "src"
			|| is_multiline && matches!(name, "value" | "rows" | "numberOfLines" | "defaultValue")
		{
			self.mark_layout(id);
		}
	}

	/// `child` を `parent` の中の `before` の前へ入れる。すでにどこかにあれば動かす。
	pub fn insert(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
		let is_element = |node: &Node| node.element().is_some();

		// 自分の子孫の中へは入れられない。
		if !self.nodes.contains_key(&child)
			|| !self.get(parent).is_some_and(is_element)
			|| self.path(parent).any(|id| id == child)
		{
			return;
		}

		self.detach(child);
		// `::after` の箱は、いつも末尾に置く。
		let end = self.end_of_children(parent);
		let siblings = &mut self.nodes.get_mut(&parent).expect("確認済み").children;
		let at = before.and_then(|before| siblings.iter().position(|id| *id == before));

		// 文字列を1つだけ持つ要素では、2つ目以降の領域を確保しない。
		if siblings.is_empty() {
			siblings.reserve_exact(1);
		}

		siblings.insert(at.unwrap_or(end), child);
		self.nodes.get_mut(&child).expect("確認済み").parent = Some(parent);
		self.mark_restyle(child);
		self.invalidate_runs(child);
		self.touch_svg(child);
	}

	/// 表示と読み込みを終えた画像を索引から外し、更新の最後にホストへ返す。
	pub fn release_image(&mut self, image: ImageState) {
		if image.is_requested() {
			self.image_owners.remove(&image.id);
			self.released_images.push((image.id, image.source));
		}

		if let Some(previous) = image.shown.filter(|shown| *shown != image.id) {
			self.image_owners.remove(&previous);
			self.released_images.push((previous, String::new()));
		}
	}

	/// 子孫ごと消す。
	pub fn remove(&mut self, id: NodeId) {
		let parent = self.nodes.get(&id).and_then(|node| node.parent);
		let mut lost_focus = false;

		self.detach(id);
		let mut stack = vec![id];

		while let Some(id) = stack.pop() {
			let Some(node) = self.nodes.remove(&id) else {
				continue;
			};

			stack.extend(node.children);
			self.stale_pictures |= node.style.paint.background_urls().next().is_some();

			// 根が別の要素の中へ移された後に、その要素ごと消えることもある。
			if self.root == Some(id) {
				self.root = None;
				self.needs_layout = true;
			}

			self.back_targets.retain(|target| *target != id);
			self.drag_backs.retain(|target| *target != id);
			self.modals.retain(|target| *target != id);

			self.out_of_flow.remove(&id);
			self.surfaces.remove(&id);
			self.vertical_drags.remove(&id);
			self.sticky.remove(&id);
			self.moving.remove(&id);
			self.delayed.remove(&id);
			self.motion_events.remove(id);
			self.revealed.remove(&id);
			self.recolor.remove(&id);
			self.svgs.remove(&id);
			self.layout_listeners.remove(&id);

			if let Content::Element(element) = node.content
				&& let Some(image) = element.image
			{
				self.release_image(*image);
			}

			let Interaction {
				hover,
				active,
				focus,
				..
			} = &mut self.interaction;

			active.retain(|_, target| *target != id);
			lost_focus |= *focus == Some(id);

			for slot in [hover, focus] {
				if *slot == Some(id) {
					*slot = None;
				}
			}
		}

		if lost_focus && let Some(parent) = parent {
			let scope = self.path(parent).find(|id| {
				let element = self.get(*id).and_then(Node::element);

				element.is_some_and(|element| element.flag("ruvoFocusScope"))
			});

			self.focus_return = scope;
		}
	}

	/// 画面全体になる要素を決める。
	pub fn set_root(&mut self, id: NodeId) {
		if self.get(id).is_some_and(|node| node.element().is_some()) {
			self.detach(id);
			self.root = Some(id);
			self.mark_restyle(id);
			self.mark_layout(id);
		}
	}

	/// 親から外す。
	fn detach(&mut self, id: NodeId) {
		let Some(parent) = self.nodes.get(&id).and_then(|node| node.parent) else {
			return;
		};

		self.invalidate_runs(id);
		self.touch_svg(id);
		self.nodes.get_mut(&id).expect("確認済み").parent = None;

		if let Some(node) = self.nodes.get_mut(&parent) {
			node.children.retain(|child| *child != id);

			if self.depends_on_siblings {
				self.restyle.push((parent, Reach::Subtree));
			}
		}
	}

	/// `svg` の中が変わったら、囲む `svg` をすべて作り直す印を付ける。
	fn touch_svg(&mut self, id: NodeId) {
		let mut next = Some(id);

		// 文字列と `text` は `svg` の外にもあるので、その親まで調べる。
		while let Some((id, node)) = next.and_then(|id| Some((id, self.nodes.get(&id)?))) {
			let tag = node.tag();

			if !(tag.is_empty() || tag == "text" || svg::is_part(tag)) {
				return;
			}

			next = node.parent;

			if let Some(state) = self.svgs.get_mut(&id) {
				state.stale = true;
			}
		}
	}

	/// 深すぎて表示しない要素があることを、一度だけ知らせる。
	pub fn warn_too_deep(&mut self, limit: usize) {
		if !self.warned_too_deep {
			self.warned_too_deep = true;
			self.warnings.push(format!(
				"Elements are nested more than {limit} levels, so deeper ones are not shown"
			));
		}
	}

	/// 実際に並べる親を返す。`display: contents` の要素は飛ばす。
	pub fn box_parent(&self, id: NodeId) -> Option<NodeId> {
		self.path(id)
			.skip(1)
			.find(|id| self.nodes[id].style.layout.display != Display::Contents)
	}

	/// 子孫も含めて、スタイルを計算し直す印を付ける。
	pub fn mark_restyle(&mut self, id: NodeId) {
		let parent = self.get(id).and_then(|node| node.parent);

		let target = match parent {
			// 根の外側は見せないので、計算し直さない。
			Some(parent) if self.depends_on_siblings && self.root != Some(id) => parent,
			_ => id,
		};

		self.restyle.push((target, Reach::Subtree));
	}

	/// 配置の結果が古くなった印を、根まで付ける。
	pub fn mark_layout(&mut self, id: NodeId) {
		self.needs_layout = true;
		let mut next = Some(id);

		while let Some(node) = next.and_then(|id| self.nodes.get_mut(&id)) {
			node.layout.cache.clear();
			next = node.parent;
		}
	}

	/// 文字列の並びを作り直す印を付ける。並びは、段落の一部にならない一番近い祖先が持つ。
	/// 途中の要素が段落に入るかは子孫にもよるので、入りうる要素の親もすべて作り直す。
	pub fn invalidate_runs(&mut self, id: NodeId) {
		let mut next = self.get(id).and_then(|node| node.parent);

		while let Some(node) = next.and_then(|id| self.nodes.get_mut(&id)) {
			node.layout.cache.items = None;

			if !node.may_join_run() {
				break;
			}

			next = node.parent;
		}

		self.mark_layout(id);
	}
}

impl<'a> ElementRef<'a> {
	/// ノードを返す。参照は、存在を確かめた番号だけで作る。
	fn node(self) -> &'a Node {
		&self.tree.nodes[&self.id]
	}

	/// `target` が自分か子孫かを返す。
	fn contains(self, target: Option<NodeId>) -> bool {
		target.is_some_and(|target| self.tree.path(target).any(|id| id == self.id))
	}
}

impl Element for ElementRef<'_> {
	/// タグ名を比べる。
	fn is_tag(self, tag: &str) -> bool {
		self.node().tag() == tag
	}

	/// `id` 属性を比べる。
	fn has_id(self, id: &str) -> bool {
		self.has_attribute("id", Some(id))
	}

	/// 持つクラスを順に渡す。
	fn each_class(self, visit: &mut dyn FnMut(&str)) {
		if let Some(element) = self.node().element() {
			element.classes.iter().for_each(|own| visit(own));
		}
	}

	/// クラスの有無を返す。
	fn has_class(self, class: &str) -> bool {
		self.node()
			.element()
			.is_some_and(|element| element.classes.iter().any(|own| &**own == class))
	}

	/// 属性の有無と値を調べる。
	fn has_attribute(self, name: &str, value: Option<&str>) -> bool {
		let own = self.node().element().and_then(|e| e.props.get(name));

		match (own, value) {
			(Some(Value::String(own)), Some(value)) => own == value,
			(Some(own), Some(value)) => *own.to_string() == *value,
			(own, None) => own.is_some(),
			(None, Some(_)) => false,
		}
	}

	/// 属性の値を文字列にする。
	fn attribute_text(self, name: &str) -> Option<String> {
		Some(match self.node().element()?.props.get(name)? {
			Value::String(text) => text.clone(),
			value => value.to_string(),
		})
	}

	/// 祖先から、名前の合うコンテナを探して、中身の大きさを返す。
	fn container(self, name: Option<&str>, needs_height: bool) -> Option<Size> {
		let mut outer = self.tree.path(self.id).skip(1);
		let found = outer.find(|id| {
			let layout = &self.tree.nodes[id].style.layout;
			let tall_enough = !needs_height || layout.container == ContainerType::Size;
			let named =
				name.is_none_or(|name| layout.container_name.iter().any(|own| &**own == name));

			layout.container != ContainerType::Normal && tall_enough && named
		})?;

		self.tree.nodes[&found].layout.container
	}

	/// 操作による状態を調べる。
	fn is_state(self, state: State) -> bool {
		let interaction = &self.tree.interaction;
		let focused = interaction.focus == Some(self.id);

		match state {
			State::Hover => self.contains(interaction.hover),
			State::Active => interaction
				.active
				.values()
				.any(|&id| self.contains(Some(id))),
			State::Focus => focused,
			State::FocusVisible => focused && interaction.focus_visible,
			State::FocusWithin => self.contains(interaction.focus),
			State::Disabled => self.node().is_disabled(),
			State::Checked => self.node().element().is_some_and(|e| e.flag("checked")),
		}
	}

	/// 親を返す。
	fn parent(self) -> Option<Self> {
		let id = self.node().parent?;

		Some(Self { id, ..self })
	}

	/// 1つ前の要素を返す。
	fn previous(self) -> Option<Self> {
		let id = self.position()?.previous()?;

		Some(Self { id, ..self })
	}

	/// 前後の要素の数を返す。
	fn siblings(self) -> (usize, usize) {
		self.position().map_or((0, 0), |position| position.counts())
	}

	/// 左側の条件をすべて満たす兄弟が前にあるかを調べる。
	fn any_previous(
		self,
		selector: &Selector,
		part: usize,
		matches: impl Fn(Self) -> bool,
	) -> bool {
		self.position().is_some_and(|position| {
			position.any_before(selector, part, |id| matches(Self { id, ..self }))
		})
	}
}

/// `selection` の `"開始,終了"`(UTF-16)を、入力欄の選択範囲にする。
fn select_range(editor: &mut Editor, value: Option<&Value>) {
	let range = value.and_then(Value::as_str).and_then(|value| {
		let (start, end) = value.split_once(',')?;

		Some(start.parse().ok()?..end.parse().ok()?)
	});

	if let Some(range) = range {
		let range = editor.to_utf8(range);

		editor.select(range.start, range.end);
	}
}

#[cfg(test)]
mod memory_tests;
