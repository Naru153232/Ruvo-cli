//! UIツリーから描画命令を作る。

mod background;
mod border;
pub(crate) mod boxes;
mod canvas;
mod control;
pub(crate) mod depth;
mod extent;
mod front;
mod glass;
mod overlay;
pub(crate) mod stacking;
mod visible;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use ruvo_platform::{
	Brush, Color, Command, Decoration, Front, LinePlace, NodeId, Point, Rect, RoundedRect, Scene,
	Size, TextPosition, TextSystem, Transform, Viewport,
};

use crate::css::style::{Display, Style};
use crate::edit::Editor;
use crate::hints::is_secure;
use crate::scroll::Bar;
use crate::selection::{RunKey, selectable_parts};
use crate::space::Space;
use crate::text::{Enclosing, Run};
use crate::tree::{Node, Tree};
pub use control::Controls;
use stacking::{Layer, Stacking};

/// 選んだ文字の背景色。
const SELECTION: Color = Color::rgba(0.23, 0.51, 0.96, 0.3);
/// 入力前の案内の濃さ。
const PLACEHOLDER_ALPHA: f32 = 0.5;
/// 端より先へ引いた量に対する、中身の伸び。
const STRETCH: f32 = 0.3;

/// 描画命令を作る途中の状態。
pub struct Painter<'a> {
	pub tree: &'a Tree,
	pub stacking: Stacking<'a>,
	pub text: &'a mut dyn TextSystem,
	pub viewport: &'a Viewport,
	/// キャレットを見せるか。点滅の途中では消える。
	pub caret_visible: bool,
	/// 今見せるスクロールバー。
	pub bars: &'a [Bar],
	/// 表示した文字のうち、選ばれている範囲。
	pub selected: HashMap<RunKey, Range<usize>>,
	pub commands: Vec<Command>,
	/// 普通の並びの中身を描いた後に、手前へ描く輪郭。要素とその枠を、描く順に積む。
	pub outlines: Vec<(NodeId, Rect)>,
	/// OS の表示を重ねる要素を集める。
	pub overlays: overlay::Stack,
	/// ホストが OS のガラスを表示できるか。
	pub native_glass: bool,
	/// OS のガラスにしている要素。この中のガラスは入れ子にせず、Ruvo が描く。
	pub glass: Option<NodeId>,
	/// 今の要素を含む、ガラスのまとまりと、つなげる距離。
	pub glass_container: Option<(NodeId, f32)>,
	/// OS のガラスより下と手前への、命令の振り分け。
	pub layers: glass::Layers,
	/// 変形か効果を掛けている祖先の数。この中では、描く位置と画面の位置が一致しない。
	pub displaced: usize,
	/// OS の操作部品にした要素。
	pub controls: Controls,
	/// 動いている画面を手前の面に分けるか。
	pub separates: bool,
	/// 手前の面に分ける候補。最初に見つけた1つだけ。
	pub moving: Option<front::Candidate>,
}

/// 描いた結果。
pub struct Painted {
	pub scene: Scene,
	/// 描画面の上に重ねる表示。
	pub overlays: Vec<ruvo_platform::Overlay>,
	/// OS のガラスの手前に描く命令。ガラスがなければ空。
	pub top: Vec<Command>,
	/// ほかのものに隠れて、OS の部品では見せられない要素。
	pub covered: BTreeSet<NodeId>,
	/// 動いている画面。`scene` と `top` には含めない。
	pub front: Option<Front>,
}

/// 中身を描いている要素。範囲を作る要素から、内側へ順に積む。
struct Step {
	id: NodeId,
	/// 切り抜きとスクロールが、描いている要素に及ぶか。
	holds: bool,
	/// 子の位置の原点。スクロールした分だけずれる。
	origin: Point,
	/// 切り抜く範囲。
	clip: Option<Rect>,
	/// 端より先へ引いて伸ばしているか。
	stretched: bool,
}

/// 切り抜きとスクロールを開き直すときの、始まりの要素とその位置と枠。
///
/// ふつうは描いている範囲自身。外側の切り抜きが中の一部にだけ及ぶ範囲では、外側の範囲になる。
#[derive(Clone, Copy)]
struct Frame {
	root: NodeId,
	at: Point,
	rect: Rect,
}

/// 固定された要素の、画面の左上からの位置を返す。
pub fn fixed_origin(tree: &Tree, id: NodeId) -> Point {
	// 配置では、親の中での位置として記録している。
	tree.path(id).fold(Point::default(), |point, id| {
		let rect = tree.nodes[&id].layout.rect;

		Point {
			x: point.x + rect.x,
			y: point.y + rect.y,
		}
	})
}

/// 文字の配置が作った命令の色を変える。
fn tint(command: &mut Command, color: Color) {
	match command {
		Command::Glyphs(run) => run.color = color,
		Command::Text(run) => run.style.color = color,
		Command::Fill { brush, .. } | Command::Stroke { brush, .. } => {
			*brush = Brush::Solid(color);
		}
		_ => {}
	}
}

/// 画面全体の描画命令と、描画面の上に重ねる表示を作る。
pub fn paint(mut painter: Painter<'_>) -> Painted {
	let mut background = Color::WHITE;

	if let Some(root) = painter.tree.root {
		let node = &painter.tree.nodes[&root];

		// 透けた根の下は白く塗る。
		if node.style.paint.background.a >= 1.0 {
			background = node.style.paint.background;
		}

		painter.node(root, Point::default(), None);
	}

	let front = front::separate(&mut painter);

	painter.layers.route(&painter.commands, false);

	let mut overlays = std::mem::take(&mut painter.overlays).finish();
	let covered = control::hide_covered(&painter.controls, &painter.commands, &mut overlays);
	let (commands, top) = std::mem::take(&mut painter.layers).finish();
	let scene = Scene {
		size: Size {
			width: painter.viewport.width,
			height: painter.viewport.height,
		},
		scale: painter.viewport.scale,
		background,
		commands,
	};

	Painted {
		scene,
		overlays,
		top,
		covered,
		front,
	}
}

impl Painter<'_> {
	/// 要素を、枠の左上を `at` に置いて描く。`frame` は、外側の切り抜きを中で開き直すときに渡す。
	///
	/// 奥行きがあれば、同じ空間にある子孫と合わせて、奥の平面から順に描く。
	fn node(&mut self, id: NodeId, at: Point, frame: Option<Frame>) {
		let tree = self.tree;

		if !depth::has_depth(tree, id) {
			self.plane(id, at, frame, None);
			return;
		}

		let planes = depth::planes(tree, id, at);

		for plane in planes.iter().filter(|plane| !depth::is_hidden(tree, plane)) {
			let frame = frame.filter(|_| plane.id == id);

			self.plane(plane.id, plane.at, frame, Some(&plane.space));
		}
	}

	/// 1つの要素の平面を描く。`space` は、奥行きがあるときの、平面から外側の座標への変形。
	fn plane(&mut self, id: NodeId, at: Point, frame: Option<Frame>, space: Option<&Space>) {
		let tree = self.tree;
		let node = &tree.nodes[&id];
		let style = node.style.clone();
		let size = node.layout.rect;

		if style.layout.display == Display::None || style.paint.opacity <= 0.0 {
			return;
		}

		let transformed = style.paint.has_transform() || space.is_some();
		let at = if transformed { at } else { self.snap_point(at) };
		let moving = match space {
			Some(_) => None,
			None => self.moving_screen(id, &style, size),
		};
		let mut sheet = None;

		if transformed {
			let moved = match space {
				Some(space) => space.flatten(),
				None => {
					let own =
						(style.paint.flat_matrix(size.width, size.height)).unwrap_or_default();

					Transform::translate(at.x, at.y)
						.then_inner(&own)
						.then_inner(&Transform::translate(-at.x, -at.y))
						.into()
				}
			};

			match moved.affine() {
				Some(moved) => self.commands.push(Command::PushTransform(moved)),
				None => {
					sheet = Some(self.commands.len());
					self.commands.push(Command::PushProjection {
						area: Rect::default(),
						matrix: moved,
					});
				}
			}

			self.overlays.push_transform(&moved);
		}

		let faded = style.paint.opacity < 1.0;

		if faded {
			self.commands
				.push(Command::PushOpacity(style.paint.opacity));
			self.overlays.push_opacity(style.paint.opacity);
		}

		let rect = Rect::new(at.x, at.y, size.width, size.height);
		let rect = if transformed { rect } else { self.snap(rect) };
		let filtered = !style.paint.filter.is_empty();

		if filtered {
			self.commands
				.push(Command::PushFilter(style.paint.filter.clone()));
		}

		let frame = frame.unwrap_or(Frame { root: id, at, rect });
		let displaces = usize::from(transformed || filtered);
		let inner = self.commands.len();

		self.displaced += displaces;
		self.controls.filters += usize::from(filtered);

		if !self.control(id, node, &style, rect) {
			let is_glass = self.glass(id, node, &style, rect);

			let outer = self.glass_container;
			let spacing = node
				.element()
				.and_then(|element| element.text("data-glass-container"));

			if let Some(spacing) = spacing {
				self.glass_container = Some((id, spacing.parse().unwrap_or(0.0)));
			}

			self.contents(id, node, &style, rect, frame);
			self.glass_container = outer;
			self.control_drawn(id);

			if is_glass {
				self.layers.route(&self.commands, true);
				self.glass = None;
			}
		}

		self.controls.filters -= usize::from(filtered);
		self.displaced -= displaces;
		let inner = inner..self.commands.len();

		if filtered {
			self.commands.push(Command::PopFilter);
		}

		if faded {
			self.commands.push(Command::PopOpacity);
			self.overlays.pop_opacity();
		}

		if transformed {
			let end = match sheet {
				Some(start) => {
					let inner = extent::extent(&self.commands[start + 1..]);

					if let Command::PushProjection { area, .. } = &mut self.commands[start] {
						*area = inner;
					}

					Command::PopProjection
				}
				None => Command::PopTransform,
			};

			self.commands.push(end);
			self.overlays.pop_transform();
		}

		if let Some(found) = moving {
			self.finish_moving(found, inner);
		}
	}

	/// `data-glass` を持つ要素を OS のガラスにする。
	///
	/// 手前の面に描いたものに重なるガラスは、順番が崩れるので Ruvo が描く。
	fn glass(&mut self, id: NodeId, node: &Node, style: &Style, rect: Rect) -> bool {
		if !self.native_glass || self.glass.is_some() || style.text.hidden {
			return false;
		}

		let Some(element) = node.element() else {
			return false;
		};
		let Some(variant) = element.text("data-glass") else {
			return false;
		};
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);
		self.layers.route(&self.commands, false);

		let shown = self.overlays.shown(rect, screen);

		if shown.width <= 0.0 || shown.height <= 0.0 || self.layers.overlaps(&shown) {
			return false;
		}

		let content = ruvo_platform::OverlayContent::Glass {
			clear: variant == "clear",
			tint: element.text("data-tint").map(|_| style.paint.background),
			radius: boxes::outer_shape(style, rect).radii[0].width,
			interactive: element.text("data-glass-interactive").is_some(),
			container: self.glass_container,
		};

		if !self.overlays.add(id, content, rect, screen) {
			return false;
		}

		self.layers.claim(shown);
		self.glass = Some(id);
		true
	}

	/// 背景と枠線、中身を描く。はみ出しを隠す指定があれば切り抜く。
	///
	/// 重ね合わせの範囲を作る要素では、奥から、負の `z-index` の段、普通の並び、残りの段の順に描く。
	fn contents(&mut self, id: NodeId, node: &Node, style: &Style, rect: Rect, frame: Frame) {
		let layers = match self.stacking.is_context(id) {
			true => self.stacking.layers(id),
			false => Vec::new(),
		};
		let (behind, front) = layers.split_at(layers.partition_point(|layer| layer.z < 0));
		let mut steps = Vec::new();
		let mut own = self.stacking.chain(frame.root, id);
		let is_atomic = self.is_atomic(id);
		let waiting = match is_atomic {
			true => std::mem::take(&mut self.outlines),
			false => Vec::new(),
		};

		self.align(frame, &own, &mut steps);

		// OS のガラスは、影、背景、枠線の代わりになる。
		if !style.text.hidden && self.glass != Some(id) {
			self.decorations(node, style, rect);
		}

		for layer in behind {
			self.layer(frame, layer, &mut steps);
		}

		own.push((id, true));
		self.align(frame, &own, &mut steps);

		let origin = steps[steps.len() - 1].origin;
		let clip = steps.iter().rev().find_map(|step| step.clip);

		// 隠した文字は透明になっている。見える部分だけを含むこともあるので、段落ごとは省かない。
		for (index, run) in node.layout.runs.iter().enumerate() {
			self.run((id, index), run, origin);
		}

		if !style.text.hidden {
			match node.tag() {
				"input" | "textarea" => self.input(id, node, style, rect),
				"image" | "svg" => self.image(node, style, rect),
				"canvas" => self.canvas(node, style, rect),
				"video" => self.video(id, node, rect),
				"native" => self.native_view(id, node, rect),
				_ => {}
			}
		}

		for child in self.stacking.in_flow(id) {
			self.child(child, origin, clip);
		}

		// 輪郭は、中身に隠れないように、普通の並びをすべて描いた後に描く。
		if style.paint.outline.is_some() && !style.text.hidden {
			self.outlines.push((id, rect));
		}

		if is_atomic {
			let outlines = std::mem::replace(&mut self.outlines, waiting);

			self.outlines_within(frame, outlines, &mut steps);
		}

		// 画面に固定した要素は、スクロールバーも覆う。
		let fixed = front.iter().position(|layer| layer.fixed);
		let (inner, over) = front.split_at(fixed.unwrap_or(front.len()));

		for layer in inner {
			self.layer(frame, layer, &mut steps);
		}

		if self.stacking.is_context(id) {
			self.bars_within(id, frame, &mut steps);
		}

		for layer in over {
			self.layer(frame, layer, &mut steps);
		}

		self.leave(0, &mut steps);
	}

	/// 普通の並びの中身を、輪郭まで含めて続けて描く要素かを返す。
	///
	/// 範囲を作る要素、位置を指定した要素、flex と grid の子が当たる。ほかの要素の輪郭は、これらの
	/// 祖先の中身の後に描くので、後に続く兄弟にも隠れない。
	fn is_atomic(&self, id: NodeId) -> bool {
		let parent = (self.tree.box_parent(id)).and_then(|parent| self.tree.get(parent));

		self.stacking.is_layer(id)
			|| parent.is_some_and(|parent| {
				matches!(parent.style.layout.display, Display::Flex | Display::Grid)
			})
	}

	/// 集めた輪郭を、それぞれの要素に及ぶ切り抜きの中で描く。
	fn outlines_within(
		&mut self,
		frame: Frame,
		outlines: Vec<(NodeId, Rect)>,
		steps: &mut Vec<Step>,
	) {
		let tree = self.tree;

		for (id, rect) in outlines {
			let chain = self.stacking.chain(frame.root, id);

			self.align(frame, &chain, steps);
			self.outline(&tree.nodes[&id].style, rect);
		}
	}

	/// 子を、切り抜く範囲と画面に入りうるときだけ描く。`origin` は子の位置の原点。
	fn child(&mut self, id: NodeId, origin: Point, clip: Option<Rect>) {
		let place = self.tree.nodes[&id].layout.rect;
		let at = Point {
			x: origin.x + place.x,
			y: origin.y + place.y,
		};

		let may_show = |clip, keeps_surfaces| {
			visible::may_show(self.tree, &self.stacking, id, at, clip, keeps_surfaces)
		};
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);

		if clip.is_some_and(|clip| !may_show(clip, false)) {
			return;
		}

		// 親が切り抜かない要素にも、画面の外は描かない。外側のスクロールの中の子孫がこれに当たる。
		if self.displaced == 0 && !may_show(screen, true) {
			return;
		}

		self.node(id, at, None);
	}

	/// 重ね合わせの範囲の段を1つ描く。
	fn layer(&mut self, frame: Frame, layer: &Layer, steps: &mut Vec<Step>) {
		if !layer.fixed {
			let chain = self.stacking.chain(frame.root, layer.id);

			self.align(frame, &chain, steps);

			let origin = steps[steps.len() - 1].origin;

			if self.stacking.is_leaky(layer.id) {
				let place = self.tree.nodes[&layer.id].layout.rect;
				let at = Point {
					x: origin.x + place.x,
					y: origin.y + place.y,
				};

				self.leave(0, steps);
				self.node(layer.id, at, Some(frame));
				return;
			}

			let clip = steps.iter().rev().find_map(|step| step.clip);

			self.child(layer.id, origin, clip);
			return;
		}

		let node = &self.tree.nodes[&layer.id];
		let is_faded = |id: NodeId| self.tree.nodes[&id].style.paint.opacity <= 0.0;

		// 透明な範囲の外で描くこともあるので、ここで確かめる。
		if !node.style.paint.top_layer && self.tree.path(layer.id).any(is_faded) {
			return;
		}

		let at = fixed_origin(self.tree, layer.id);
		let size = node.layout.rect;

		self.leave(0, steps);
		self.overlays
			.begin_fixed(Rect::new(at.x, at.y, size.width, size.height));
		self.node(layer.id, at, None);
	}

	/// `chain` の最後の要素の、中身の座標と切り抜きに合わせる。続けて使う部分は、開いたままにする。
	fn align(&mut self, frame: Frame, chain: &[(NodeId, bool)], steps: &mut Vec<Step>) {
		let kept = (steps.iter().zip(chain))
			.take_while(|(step, (id, holds))| (step.id, step.holds) == (*id, *holds))
			.count();

		self.leave(kept, steps);

		for (id, holds) in &chain[kept..] {
			let (at, rect) = match steps.last() {
				None => (frame.at, frame.rect),
				Some(Step { origin, .. }) => {
					let place = self.tree.nodes[id].layout.rect;
					// 間の要素は変形しないので、[`Self::node`] と同じ丸め方をする。
					let at = self.snap_point(Point {
						x: origin.x + place.x,
						y: origin.y + place.y,
					});

					(
						at,
						self.snap(Rect::new(at.x, at.y, place.width, place.height)),
					)
				}
			};
			let step = self.enter(*id, *holds, at, rect);

			steps.push(step);
		}
	}

	/// 要素の中身の切り抜きと、端より先へ引いた変形を始める。`holds` でなければ、位置だけを求める。
	fn enter(&mut self, id: NodeId, holds: bool, at: Point, rect: Rect) -> Step {
		let node = &self.tree.nodes[&id];
		let clip = match holds {
			true => boxes::clip_shape(&node.style, rect),
			false => None,
		};

		if let Some(clip) = clip {
			self.commands.push(Command::PushClip(clip));
			self.overlays.push_clip(clip.rect);
		}

		let stretch = clip.and_then(|_| stretch(node, rect));

		if let Some(stretch) = stretch {
			self.commands.push(Command::PushTransform(stretch));
			self.overlays.push_transform(&stretch.into());
			self.displaced += 1;
		}

		let offset = match holds {
			true => node.layout.offset(),
			false => Point::default(),
		};

		Step {
			id,
			holds,
			origin: Point {
				x: at.x - offset.x,
				y: at.y - offset.y,
			},
			clip: clip.map(|clip| clip.rect),
			stretched: stretch.is_some(),
		}
	}

	/// `kept` 個より内側の切り抜きと変形を終える。
	fn leave(&mut self, kept: usize, steps: &mut Vec<Step>) {
		while steps.len() > kept
			&& let Some(mut step) = steps.pop()
		{
			self.relax(&mut step);

			if step.clip.is_some() {
				self.commands.push(Command::PopClip);
				self.overlays.pop_clip();
			}
		}
	}

	/// 端より先へ引いた変形だけを終える。
	fn relax(&mut self, step: &mut Step) {
		if std::mem::take(&mut step.stretched) {
			self.displaced -= 1;
			self.commands.push(Command::PopTransform);
			self.overlays.pop_transform();
		}
	}

	/// 範囲の中で動いている要素のスクロールバーを、中身の手前に描く。
	fn bars_within(&mut self, id: NodeId, frame: Frame, steps: &mut Vec<Step>) {
		let (tree, bars) = (self.tree, self.bars);

		for target in bars.iter().map(Bar::target) {
			let context = tree.path(target).find(|id| self.stacking.is_context(*id));

			if context != Some(id) {
				continue;
			}

			let mut chain = self.stacking.chain(frame.root, target);

			chain.push((target, true));
			self.align(frame, &chain, steps);

			if let Some(mut step) = steps.pop() {
				self.relax(&mut step);

				if let Some(clip) = step.clip {
					self.scrollbars(target, &tree.nodes[&target], clip);
				}

				// 変形を終えたので、この後の段では開き直す。
				steps.push(step);
				self.leave(chain.len() - 1, steps);
			}
		}
	}

	/// 動画の要素の中身の枠に、OS の再生の表示を重ねる。開いていない動画なら何もしない。
	fn video(&mut self, id: NodeId, node: &Node, rect: Rect) {
		let Some(element) = node.element() else {
			return;
		};
		let media = element
			.props
			.get("player")
			.and_then(serde_json::Value::as_u64);
		let Some(media) = media.filter(|media| *media > 0) else {
			return;
		};
		let content = ruvo_platform::OverlayContent::Video {
			media,
			fit: ruvo_platform::VideoFit::parse(element.text("fit")),
			controls: element
				.props
				.get("controls")
				.and_then(serde_json::Value::as_bool)
				== Some(true),
		};
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);

		self.overlays
			.add(id, content, content_rect(node, rect), screen);
	}

	/// ネイティブの部品の中身の枠に、OS の表示を重ねる。
	fn native_view(&mut self, id: NodeId, node: &Node, rect: Rect) {
		let Some(element) = node.element() else {
			return;
		};
		let (Some(module), Some(data)) = (element.text("view"), element.text("data")) else {
			return;
		};
		let icons = match module {
			"tabBar" => node
				.children
				.iter()
				.map(|id| self.icon_scene(*id))
				.collect(),
			_ => Vec::new(),
		};
		let content = ruvo_platform::OverlayContent::Native {
			module: module.to_owned(),
			icons,
			// 絵柄は OS が描くので、タブの選択色などの CSS の文字の色を知らせる。
			data: if module == "symbol" {
				with_color(data, node.style.text.visible_color())
			} else {
				data.to_owned()
			},
		};
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);

		self.overlays
			.add(id, content, content_rect(node, rect), screen);
	}

	/// 要素の中で最初に見つかる画像か `svg` を、左上を原点にした別の画面として描く。
	///
	/// OS の部品に渡す絵柄は、画面に出さない (`visibility: hidden`) ので、ここで描く。
	fn icon_scene(&mut self, id: NodeId) -> Option<Scene> {
		let tree = self.tree;
		let node = tree.nodes.get(&id)?;

		if !matches!(node.tag(), "image" | "svg") {
			return node
				.children
				.iter()
				.find_map(|child| self.icon_scene(*child));
		}

		let size = Size {
			width: node.layout.rect.width,
			height: node.layout.rect.height,
		};
		let held = std::mem::take(&mut self.commands);

		self.image(
			node,
			&node.style,
			Rect::new(0.0, 0.0, size.width, size.height),
		);

		let commands = std::mem::replace(&mut self.commands, held);

		(!commands.is_empty()).then(|| Scene {
			size,
			scale: self.viewport.scale,
			background: Color::TRANSPARENT,
			commands,
		})
	}

	/// 段落と、その中の選択範囲を描く。
	fn run(&mut self, key: RunKey, run: &Run, origin: Point) {
		if let Some(layout) = &run.shown {
			let at = self.snap_point(Point {
				x: origin.x + run.rect.x,
				y: origin.y + run.rect.y,
			});
			let parts = self.enclosed(run, layout.as_ref(), at);

			for (id, style, rect) in &parts {
				self.decorations(&self.tree.nodes[id], style, *rect);
			}

			if let Some(range) = self.selected.get(&key).cloned() {
				let mut start = 0;

				// 入れ子の `Text` は、部分ごとに違う色を持てる。
				for &(end, color) in &run.selection_colors {
					let piece = range.start.max(start)..range.end.min(end);

					start = end;

					if piece.is_empty() {
						continue;
					}

					for piece in selectable_parts(self.tree, run, piece) {
						for part in layout.selection(piece) {
							self.fill(part.offset(at.x, at.y).into(), color.unwrap_or(SELECTION));
						}
					}
				}
			}

			let start = self.commands.len();

			layout.draw(at, &mut self.commands);

			if let Some(color) = run.tint {
				for command in &mut self.commands[start..] {
					tint(command, color);
				}
			}

			for (_, style, rect) in &parts {
				self.outline(style, *rect);
			}
		}
	}

	/// 段落の中の、見える要素の枠を行ごとに返す。行で分かれた所の枠線と角の丸みは除く。
	fn enclosed(
		&self,
		run: &Run,
		layout: &dyn ruvo_platform::TextLayout,
		at: Point,
	) -> Vec<(NodeId, Rc<Style>, Rect)> {
		let shown = |item: &Enclosing| {
			// 配置し直す前は、消えた要素が残っていることがある。
			let node = self.tree.get(item.id)?;

			(!node.style.text.hidden && node.style.paint.has_box(&node.style.layout))
				.then_some(node)
		};

		if run.boxes.iter().all(|item| shown(item).is_none()) {
			return Vec::new();
		}

		let parts = layout.boxes().into_iter().filter_map(|part| {
			let item = &run.boxes[part.index];
			let mut style = shown(item)?.style.clone();
			let base = run.rect.width;
			let layout = &style.layout;
			let outer = |side: usize| layout.padding[side].resolve(base) + layout.border[side];
			let margin = |side: usize| layout.margin[side].map_or(0.0, |size| size.resolve(base));
			let rtl = run.rtl;
			// 右から左へ書く段落では、右の端が始まりになる。
			let (left, right) = match rtl {
				true => (part.ends, part.starts),
				false => (part.starts, part.ends),
			};
			let left_margin = if left { margin(3) } else { 0.0 };
			let right_margin = if right { margin(1) } else { 0.0 };
			let rect = Rect::new(
				at.x + part.rect.x + left_margin,
				at.y + part.rect.y - outer(0),
				part.rect.width - left_margin - right_margin,
				part.rect.height + outer(0) + outer(2),
			);

			if !(left && right) {
				let cut = Rc::make_mut(&mut style);

				for (kept, side, corners) in [(left, 3, [0, 3]), (right, 1, [1, 2])] {
					if !kept {
						cut.layout.border[side] = 0.0;

						for corner in corners {
							cut.paint.radius[corner] = Default::default();
						}
					}
				}
			}

			Some((item.id, style, self.snap(rect)))
		});

		parts.collect()
	}

	/// 入力欄の文字、選択範囲、キャレットを描く。
	fn input(&mut self, id: NodeId, node: &Node, style: &Style, rect: Rect) {
		let Some(element) = node.element() else {
			return;
		};
		let Some(editor) = &element.editor else {
			return;
		};
		let focused = self.tree.interaction.focus == Some(id);
		let inner = content_rect(node, rect);
		let shown = shown_text(element, editor.text());
		let (mut paragraph, width) = editor.paragraph(&shown, style);

		if shown.is_empty() {
			let placeholder = element.text("placeholder").unwrap_or_default();

			placeholder.clone_into(&mut paragraph.spans[0].text);

			match style.text.placeholder_color {
				Some(color) => paragraph.spans[0].style.color = color,
				None => paragraph.spans[0].style.color.a *= PLACEHOLDER_ALPHA,
			}
		} else if let (Some(range), true) = (editor.composing(), focused) {
			underline(&mut paragraph, shown_range(element, editor.text(), range));
		}

		let layout = self.text.layout(&paragraph, width);
		let origin = self.snap_point(text_origin(node, editor, inner, layout.size().height));

		// 複数行の欄は、`overflow` の指定で余白の外側を切り抜く。
		if !editor.is_multiline() {
			self.commands.push(Command::PushClip(inner.into()));
		}

		if focused {
			let selection = shown_range(element, editor.text(), editor.selection());

			for part in layout.selection(selection) {
				let color = style.text.selection_color.unwrap_or(SELECTION);

				self.fill(part.offset(origin.x, origin.y).into(), color);
			}
		}

		layout.draw(origin, &mut self.commands);

		if focused && self.caret_visible && editor.selection().is_empty() {
			let at = shown_range(element, editor.text(), editor.caret()..editor.caret()).start;
			let at = if editor.text().is_empty() { 0 } else { at };
			let position = TextPosition {
				offset: at,
				line_end: editor.at_line_end(),
			};
			let mut caret = layout.caret_at(position).offset(origin.x, origin.y);

			caret.width = 1.5;
			// 行の右端でも切れないようにする。
			caret.x = caret.x.min(inner.right() - caret.width);
			let caret = self.snap(caret);

			let color = style.text.caret_color.unwrap_or(style.color());

			self.fill(caret.into(), color);
		}

		if !editor.is_multiline() {
			self.commands.push(Command::PopClip);
		}
	}

	/// 四角形を1色で塗る。
	fn fill(&mut self, shape: RoundedRect, color: Color) {
		if !color.is_transparent() {
			let brush = ruvo_platform::Brush::Solid(color);

			self.commands.push(Command::Fill { shape, brush });
		}
	}

	/// 点を物理ピクセルに合わせる。
	fn snap_point(&self, point: Point) -> Point {
		Point {
			x: self.snap_value(point.x),
			y: self.snap_value(point.y),
		}
	}

	/// 辺を物理ピクセルに合わせる。隣り合う要素の間に隙間ができない。
	fn snap(&self, rect: Rect) -> Rect {
		let (x, y) = (self.snap_value(rect.x), self.snap_value(rect.y));
		let (right, bottom) = (
			self.snap_value(rect.right()),
			self.snap_value(rect.bottom()),
		);

		Rect::new(x, y, right - x, bottom - y)
	}

	/// 長さを物理ピクセルの倍数に丸める。
	fn snap_value(&self, value: f32) -> f32 {
		(value * self.viewport.scale).round() / self.viewport.scale
	}
}

/// 端より先へ引いたときの、伸びる変形を返す。動かした先の端を固定して広げる。
/// `rect` は、変形の前後の位置を表す座標での、要素の枠。
pub fn stretch(node: &Node, rect: Rect) -> Option<Transform> {
	let by = node.layout.stretch;

	if by == Point::default() {
		return None;
	}

	let view = rect.inset(node.style.layout.border_insets());

	let grow = |by: f32, size: f32| 1.0 + by.abs() * STRETCH / size.max(1.0);
	let anchor = |by: f32, start: f32, end: f32| if by > 0.0 { end } else { start };
	let (x, y) = (
		anchor(by.x, view.x, view.right()),
		anchor(by.y, view.y, view.bottom()),
	);
	let scale = Transform::scale(grow(by.x, view.width), grow(by.y, view.height));

	Some(
		Transform::translate(x, y)
			.then_inner(&scale)
			.then_inner(&Transform::translate(-x, -y)),
	)
}

/// 余白と枠線の内側を返す。
pub fn content_rect(node: &Node, rect: Rect) -> Rect {
	let [top, right, bottom, left] = node.layout.padding;

	rect.inset(node.style.layout.border_insets())
		.inset(ruvo_platform::Insets {
			top,
			right,
			bottom,
			left,
		})
}

/// 入力欄の文字の左上の位置を返す。1行の欄は縦の中央に、複数行の欄は上から並べる。
pub fn text_origin(node: &Node, editor: &Editor, inner: Rect, height: f32) -> Point {
	match editor.is_multiline() {
		true => Point {
			x: inner.x - node.layout.offset().x,
			y: inner.y - node.layout.offset().y,
		},
		false => Point {
			x: inner.x - editor.scroll,
			y: inner.y + (inner.height - height) / 2.0,
		},
	}
}

/// 画面に出す文字を返す。隠す欄では、1文字を1つの点にする。
pub fn shown_text(element: &crate::tree::ElementData, text: &str) -> String {
	match is_secure(element) {
		true => "•".repeat(text.chars().count()),
		false => text.to_owned(),
	}
}

/// 文字の範囲を、画面に出す文字の範囲にする。
pub fn shown_range(
	element: &crate::tree::ElementData,
	text: &str,
	range: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
	let secure = is_secure(element);
	let convert = |offset: usize| match secure {
		true => text[..offset].chars().count() * "•".len(),
		false => offset,
	};

	convert(range.start)..convert(range.end)
}

/// 画面に出す文字の位置を、元の文字の位置にする。`shown_range` の逆。
pub fn source_offset(element: &crate::tree::ElementData, text: &str, shown: usize) -> usize {
	match is_secure(element) {
		true => {
			let index = shown.div_ceil("•".len());

			text.char_indices()
				.nth(index)
				.map_or(text.len(), |(at, _)| at)
		}
		false => shown,
	}
}

/// 変換中の範囲に下線を引く。
fn underline(paragraph: &mut ruvo_platform::Paragraph, range: std::ops::Range<usize>) {
	let span = paragraph.spans.remove(0);
	let part = |text: &str, underline: bool| {
		let mut style = span.style.clone();

		if underline {
			style.decorations.push(Decoration::new(LinePlace::Under));
		}

		ruvo_platform::Span {
			text: text.to_owned(),
			style,
		}
	};
	let parts = [
		part(&span.text[..range.start], false),
		part(&span.text[range.clone()], true),
		part(&span.text[range.end..], false),
	];
	let parts = parts.into_iter().filter(|span| !span.text.is_empty());

	paragraph.spans.extend(parts);
}

/// 部品の値の `props` に、`inherited` として色を `#rrggbb` で足す。読めない値はそのまま返す。
fn with_color(data: &str, color: Color) -> String {
	let Ok(mut value) = serde_json::from_str::<serde_json::Value>(data) else {
		return data.to_owned();
	};
	let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;

	if let Some(props) = value
		.get_mut("props")
		.and_then(serde_json::Value::as_object_mut)
	{
		let hex = format!(
			"#{:02x}{:02x}{:02x}",
			byte(color.r),
			byte(color.g),
			byte(color.b)
		);

		props.insert("inherited".to_owned(), hex.into());
	}

	value.to_string()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 絵柄の値に CSS の色が入り、ほかの値は残る。
	#[test]
	fn symbol_receives_the_text_color() {
		let color = Color {
			r: 0.0,
			g: 122.0 / 255.0,
			b: 1.0,
			a: 1.0,
		};
		let data = with_color(r#"{"instance":1,"props":{"name":"house"}}"#, color);
		let value: serde_json::Value = serde_json::from_str(&data).unwrap();

		assert_eq!(value["props"]["inherited"], "#007aff");
		assert_eq!(value["props"]["name"], "house");
		assert_eq!(value["instance"], 1);
	}
}
