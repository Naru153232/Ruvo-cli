//! ウィジェットに置く要素を、共通の CSS で計算済みの小さな表示データに直す。
//!
//! ウィジェットは OS の別プロセスが描くため、JS も Engine の描画命令も届かない。アプリが動いて
//! いる間に文字、色、余白だけの木へ直し、OS 側は計算せずに自分の部品へ移す。
//! 形式は docs/decisions/widgets.md に記録する。

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use ruvo_platform::{
	Color, ColorScheme, DeviceError, JsEngine, LogLevel, NodeId, Platform, ScriptError, TextAlign,
	Viewport,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::css::cascade::StyleSet;
use crate::css::style::{Align, Direction, Display, Justify, LayoutStyle, Style, WhiteSpace, Wrap};
use crate::css::value::Length;
use crate::device::reply;
use crate::restyle::Restyler;
use crate::tree::{Content, Node, Tree};

/// SDK から受け取る JSON の上限。
const MAX_INPUT: usize = 64 * 1024;
/// 表示データの上限。OS のプロセス間通信と、起動の短い拡張機能で扱える大きさにする。
const MAX_OUTPUT: usize = 64 * 1024;
/// 日時ごとの中身の数と、その全体の大きさの上限。
const MAX_STEPS: usize = 64;
const MAX_TIMELINE: usize = 256 * 1024;
/// 要素の数。文字だけのまとまりも1つと数える。
const MAX_NODES: usize = 64;
/// 入れ子の深さ。Android の RemoteViews は 10 段を超える入れ子を拒否する。
const MAX_DEPTH: usize = 8;
/// `vw` や `@media` の計算に使う、仮の画面の一辺。
const SIDE: f32 = 160.0;

/// 要素を作る命令。普段の画面に送るものと同じ形で、番号はこの中だけで使う。
#[derive(Deserialize)]
struct Input {
	root: NodeId,
	ops: Vec<Vec<Value>>,
}

/// 日時ごとの中身の依頼。日時の順に並ぶ。`current` は、送る時点で出すものの番号。
#[derive(Deserialize)]
struct TimelineInput {
	current: usize,
	entries: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
	date: f64,
	#[serde(flatten)]
	input: Input,
}

/// 親が子を並べる向きと、交差する向きの揃え方。
#[derive(Clone, Copy)]
struct Flow {
	row: bool,
	align: Align,
}

/// 表示データの組み立てに使う値。
struct Builder<'a> {
	tree: &'a Tree,
	light: HashMap<NodeId, Rc<Style>>,
	root: NodeId,
	count: usize,
	/// 反映できない指定の名前。
	ignored: BTreeSet<&'static str>,
}

/// SDK からの依頼を処理し、結果を一度だけ返す。
pub(super) fn request(
	platform: &mut impl Platform,
	js: &mut impl JsEngine,
	styles: &StyleSet,
	id: u64,
	args: &[Value],
) -> Result<(), ScriptError> {
	if id == 0 || id > (1 << 53) - 1 {
		return Ok(());
	}

	// 依頼はその場で終わるので、中止するものは残っていない。
	if matches!(args, [Value::String(method)] if method == "cancel") {
		return Ok(());
	}

	let result = update(platform, styles, args).map(|()| None);

	reply(js, platform.now(), id, result)
}

/// 入力を検査して表示データを作り、ホストに保存と表示を頼む。
fn update(
	platform: &mut impl Platform,
	styles: &StyleSet,
	args: &[Value],
) -> Result<(), DeviceError> {
	if !platform.supports_widgets() {
		return Err(DeviceError::Unavailable);
	}

	let [
		Value::String(method),
		Value::String(name),
		Value::String(input),
	] = args
	else {
		return Err(DeviceError::Invalid);
	};

	if !valid_name(name) {
		return Err(DeviceError::Invalid);
	}

	let (content, ignored) = match method.as_str() {
		"update" => single(styles, input)?,
		"timeline" => timeline(styles, input)?,
		_ => return Err(DeviceError::Invalid),
	};

	if !ignored.is_empty() {
		let names = ignored.into_iter().collect::<Vec<_>>().join("、");

		platform.log(
			LogLevel::Warn,
			&format!("Widget {name} cannot apply these settings: {names}"),
		);
	}

	platform.update_widget(name, &content)
}

/// 設定ファイルの検査と同じ規則で名前を確かめる。
fn valid_name(name: &str) -> bool {
	name.len() <= 40
		&& name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
		&& name
			.bytes()
			.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// 今の中身 1 つだけの表示データを作る。
fn single(styles: &StyleSet, input: &str) -> Result<(String, BTreeSet<&'static str>), DeviceError> {
	if input.len() > MAX_INPUT {
		return Err(DeviceError::TooLarge);
	}

	let input: Input = serde_json::from_str(input).map_err(|_| DeviceError::Invalid)?;
	let (root, ignored) = encode(styles, &input)?;
	let content = json!({ "version": 1, "root": root }).to_string();

	if content.len() > MAX_OUTPUT {
		return Err(DeviceError::TooLarge);
	}

	Ok((content, ignored))
}

/// 日時ごとの中身の表示データを作る。`root` は、予定を読まないホストが出す今の中身。
fn timeline(
	styles: &StyleSet,
	input: &str,
) -> Result<(String, BTreeSet<&'static str>), DeviceError> {
	if input.len() > MAX_TIMELINE {
		return Err(DeviceError::TooLarge);
	}

	let input: TimelineInput = serde_json::from_str(input).map_err(|_| DeviceError::Invalid)?;

	if input.entries.len() > MAX_STEPS {
		return Err(DeviceError::TooLarge);
	}

	let mut steps = Vec::new();
	let mut ignored = BTreeSet::new();

	for step in &input.entries {
		let (root, names) = encode(styles, &step.input)?;

		ignored.extend(names);
		steps.push(json!({ "date": step.date, "root": root }));
	}

	let current = steps.get(input.current).ok_or(DeviceError::Invalid)?["root"].clone();
	let content = json!({ "version": 1, "root": current, "timeline": steps }).to_string();

	if content.len() > MAX_TIMELINE {
		return Err(DeviceError::TooLarge);
	}

	Ok((content, ignored))
}

/// 画面とは別の木に要素を作り、明るい配色と暗い配色の両方でスタイルを決める。
fn encode(
	styles: &StyleSet,
	input: &Input,
) -> Result<(Value, BTreeSet<&'static str>), DeviceError> {
	let mut tree = Tree::default();

	for op in &input.ops {
		apply(&mut tree, op)?;
	}

	if !tree
		.get(input.root)
		.is_some_and(|node| node.element().is_some() && node.parent.is_none())
	{
		return Err(DeviceError::Invalid);
	}

	tree.set_root(input.root);
	restyle(&mut tree, styles, ColorScheme::Light);
	let light = tree
		.nodes
		.iter()
		.map(|(id, node)| (*id, node.base.clone()))
		.collect();

	tree.mark_restyle(input.root);
	restyle(&mut tree, styles, ColorScheme::Dark);
	let mut builder = Builder {
		tree: &tree,
		light,
		root: input.root,
		count: 0,
		ignored: BTreeSet::new(),
	};
	let flow = Flow {
		row: false,
		align: Align::Stretch,
	};
	let root = builder
		.element(input.root, 1, flow)?
		.unwrap_or_else(|| json!({ "type": "column", "children": [] }));

	Ok((root, builder.ignored))
}

/// 要素を作る命令だけを受け付ける。置けない要素は、消さずに誤りとして返す。
fn apply(tree: &mut Tree, op: &[Value]) -> Result<(), DeviceError> {
	let id = |index: usize| op.get(index).and_then(Value::as_u64);
	let text = |index: usize| op.get(index).and_then(Value::as_str);
	let (Some(kind), Some(target)) = (text(0), id(1)) else {
		return Err(DeviceError::Invalid);
	};

	match (kind, text(2)) {
		("create", Some(tag @ ("view" | "text"))) => tree.create(target, tag),
		("text", Some(value)) => tree.create_text(target, value),
		("prop", Some(name)) => tree.set_prop(target, name, op.get(3).unwrap_or(&Value::Null)),
		("insert", _) => tree.insert(target, id(2).ok_or(DeviceError::Invalid)?, id(3)),
		_ => return Err(DeviceError::Invalid),
	}

	Ok(())
}

/// 配色だけを変えた仮の画面でスタイルを計算する。動きは OS 側で再生できないので止める。
fn restyle(tree: &mut Tree, styles: &StyleSet, color_scheme: ColorScheme) {
	let viewport = Viewport {
		color_scheme,
		reduced_motion: true,
		..Viewport::new(SIDE, SIDE, 1.0)
	};

	Restyler {
		tree,
		styles,
		viewport: &viewport,
		now: 0.0,
	}
	.run();
}

impl Builder<'_> {
	/// 要素を1つ加え、上限を確かめる。
	fn count(&mut self, depth: usize) -> Result<(), DeviceError> {
		self.count += 1;

		if self.count > MAX_NODES || depth > MAX_DEPTH {
			return Err(DeviceError::TooLarge);
		}

		Ok(())
	}

	/// 要素と子孫を表示データにする。`display: none` なら `None`。
	fn element(
		&mut self,
		id: NodeId,
		depth: usize,
		parent: Flow,
	) -> Result<Option<Value>, DeviceError> {
		let tree = self.tree;
		let node = tree.get(id).ok_or(DeviceError::Invalid)?;
		let light = self.light[&id].clone();
		let dark = node.base.clone();

		if light.layout.display == Display::None {
			return Ok(None);
		}

		self.count(depth)?;
		self.check(id, &light);
		let mut data = Map::new();

		self.frame(&mut data, node, [&light, &dark], parent);

		if node.tag() == "text" {
			let mut text = String::new();

			collect_text(tree, node, &mut text);
			describe_text(&mut data, &text, [&light, &dark]);
		} else {
			self.container(&mut data, node, [&light, &dark], depth)?;
		}

		Ok(Some(Value::Object(data)))
	}

	/// 子を並べる枠の値を書く。隣り合う文字列は、画面と同じように1つの段落にする。
	fn container(
		&mut self,
		data: &mut Map<String, Value>,
		node: &Node,
		styles: [&Style; 2],
		depth: usize,
	) -> Result<(), DeviceError> {
		let layout = &styles[0].layout;
		let flex = layout.display == Display::Flex;
		let row = layout.is_row();
		let reverse = flex
			&& matches!(
				layout.direction,
				Direction::RowReverse | Direction::ColumnReverse
			);
		let flow = Flow {
			row,
			align: if flex {
				layout.align_items
			} else {
				Align::Stretch
			},
		};
		let mut children = Vec::new();
		let mut text = String::new();

		for child in &node.children {
			let child = self.tree.get(*child).map(|node| (*child, &node.content));

			match child {
				Some((_, Content::Text(part))) => text.push_str(part),
				Some((id, Content::Element(_))) => {
					self.paragraph(&mut children, &mut text, styles, depth + 1, flow)?;
					children.extend(self.element(id, depth + 1, flow)?);
				}
				None => {}
			}
		}

		self.paragraph(&mut children, &mut text, styles, depth + 1, flow)?;

		if reverse {
			children.reverse();
		}

		let gap = if row {
			layout.column_gap
		} else {
			layout.row_gap
		};

		data.insert("type".into(), if row { "row" } else { "column" }.into());
		data.insert("children".into(), children.into());

		if flex {
			data.insert(
				"justify".into(),
				justify(layout.justify_content.along(row, reverse, false), reverse).into(),
			);
			data.insert("gap".into(), pixels(gap).into());
		}

		Ok(())
	}

	/// ためた文字列を、親の書式を持つ1つの段落にする。空白だけなら何も加えない。
	fn paragraph(
		&mut self,
		children: &mut Vec<Value>,
		text: &mut String,
		styles: [&Style; 2],
		depth: usize,
		flow: Flow,
	) -> Result<(), DeviceError> {
		let text = std::mem::take(text);

		if text.trim().is_empty() {
			return Ok(());
		}

		self.count(depth)?;
		let mut data = Map::new();

		data.insert("cross".into(), cross(flow.align).into());
		describe_text(&mut data, &text, styles);
		children.push(Value::Object(data));

		Ok(())
	}

	/// 大きさ、余白、背景と読み上げる名前を書く。
	fn frame(
		&mut self,
		data: &mut Map<String, Value>,
		node: &Node,
		[light, dark]: [&Style; 2],
		parent: Flow,
	) {
		let layout = &light.layout;
		let full = |length: Option<Length>| length == Some(Length::percent(1.0));
		let (main, side) = if parent.row {
			(layout.width, layout.height)
		} else {
			(layout.height, layout.width)
		};
		let align = if full(side) {
			Align::Stretch
		} else {
			layout.align_self.unwrap_or(parent.align)
		};

		data.insert("cross".into(), cross(align).into());

		if layout.grow > 0.0 || full(main) {
			data.insert("grow".into(), true.into());
		}

		for (name, length) in [("width", layout.width), ("height", layout.height)] {
			if let Some(length) = length.filter(|length| !length.has_percent()) {
				data.insert(name.into(), length.px.max(0.0).into());
			}
		}

		if layout.padding.iter().any(|side| pixels(*side) > 0.0) {
			data.insert("padding".into(), json!(layout.padding.map(pixels)));
		}

		if light.paint.background.a > 0.0 || dark.paint.background.a > 0.0 {
			let colors = [light.paint.background, dark.paint.background].map(hex);

			data.insert("background".into(), json!(colors));
		}

		let radius = pixels(light.paint.radius[0][0]);

		if radius > 0.0 {
			data.insert("radius".into(), radius.into());
		}

		let label = node
			.element()
			.and_then(|element| element.text("aria-label"));

		if let Some(label) = label {
			data.insert("label".into(), label.into());
		}

		// WidgetLink と WidgetButton が付ける、押したときの指定。
		for (prop, name) in [("ruvoHref", "href"), ("ruvoAction", "action")] {
			let value = node.element().and_then(|element| element.text(prop));

			if let Some(value) = value {
				data.insert(name.into(), value.into());
			}
		}
	}

	/// OS の部品へ移せない指定を覚え、開発者に知らせる。
	fn check(&mut self, id: NodeId, style: &Style) {
		let Style { layout, paint, .. } = style;
		let initial = LayoutStyle::default();
		let sized = |length: Option<Length>| {
			length.is_some_and(|length| length.has_percent() && length != Length::percent(1.0))
		};
		let checks = [
			(
				"percentage width and height",
				sized(layout.width) || sized(layout.height),
			),
			(
				"size limits such as min-width",
				layout.min_width.is_some()
					|| layout.min_height.is_some()
					|| layout.max_width.is_some()
					|| layout.max_height.is_some(),
			),
			("display: grid", layout.display == Display::Grid),
			("margin", layout.margin != initial.margin),
			("position", layout.position != initial.position),
			("order", layout.order != 0),
			("flex-wrap", layout.wrap != Wrap::NoWrap),
			("border", layout.border != initial.border),
			(
				"overflow",
				id != self.root && layout.overflow_y != initial.overflow_y,
			),
			("background-image", paint.has_background_image()),
			("clip-path", paint.clip_path.is_some()),
			("mask", paint.mask.is_some()),
			("box-shadow", !paint.shadows.is_empty()),
			("transform", paint.has_transform()),
			("opacity", paint.opacity < 1.0),
		];

		self.ignored
			.extend(checks.into_iter().filter(|item| item.1).map(|item| item.0));
	}
}

/// `text` とその子孫の文字をつなぐ。部分ごとの書式は使わない。
fn collect_text(tree: &Tree, node: &Node, text: &mut String) {
	for child in node.children.iter().filter_map(|id| tree.get(*id)) {
		match &child.content {
			Content::Text(part) => text.push_str(part),
			Content::Element(_) if child.base.layout.display == Display::None => {}
			Content::Element(_) => collect_text(tree, child, text),
		}
	}
}

/// 文字と書式を書く。OS の文字サイズの設定は、表示する側が掛ける。
fn describe_text(data: &mut Map<String, Value>, text: &str, [light, dark]: [&Style; 2]) {
	let align = match light.text.align {
		TextAlign::Center => "center",
		TextAlign::End => "end",
		_ => "start",
	};
	let font = &light.text.font;

	data.insert("type".into(), "text".into());
	data.insert(
		"text".into(),
		collapse(text, light.text.white_space).trim().into(),
	);
	data.insert("size".into(), font.size.into());
	data.insert("bold".into(), (font.weight >= 600).into());
	data.insert("align".into(), align.into());
	data.insert(
		"color".into(),
		json!([light.color(), dark.color()].map(hex)),
	);

	if matches!(light.text.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre) {
		data.insert("lines".into(), 1.into());
	}
}

/// 画面の段落と同じ規則で空白をまとめる。`pre` と `pre-wrap` は書いたとおりに残す。
fn collapse(text: &str, white_space: WhiteSpace) -> String {
	if matches!(white_space, WhiteSpace::Pre | WhiteSpace::PreWrap) {
		return text.to_owned();
	}

	let mut result = String::with_capacity(text.len());
	let mut after_space = false;

	for character in text.chars() {
		if character == '\n' && white_space == WhiteSpace::PreLine {
			if result.ends_with(' ') {
				result.pop();
			}

			result.push('\n');
			after_space = true;
		} else if matches!(character, ' ' | '\n' | '\r' | '\t') {
			if !after_space {
				result.push(' ');
			}

			after_space = true;
		} else {
			result.push(character);
			after_space = false;
		}
	}

	result
}

/// 基準の決まらない割合を除いた、0 以上の長さを返す。
fn pixels(length: Length) -> f32 {
	length.px.max(0.0)
}

/// 透明度、赤、緑、青の順の16進数で色を書く。
fn hex(color: Color) -> String {
	let [r, g, b, a] = color.to_rgba8();

	format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
}

/// 交差する向きの揃え方の名前を返す。
fn cross(align: Align) -> &'static str {
	match align {
		Align::Start | Align::FlexStart | Align::SelfStart | Align::Left | Align::Baseline => {
			"start"
		}
		Align::Center => "center",
		Align::End | Align::FlexEnd | Align::SelfEnd | Align::Right => "end",
		Align::Stretch => "stretch",
	}
}

/// 並べる向きの揃え方の名前を返す。逆順では始まりと終わりも入れ替える。
fn justify(value: Justify, reverse: bool) -> &'static str {
	match value {
		Justify::Center => "center",
		Justify::Between | Justify::Around | Justify::Evenly => "between",
		Justify::End if reverse => "start",
		Justify::End => "end",
		_ if reverse => "end",
		_ => "start",
	}
}
