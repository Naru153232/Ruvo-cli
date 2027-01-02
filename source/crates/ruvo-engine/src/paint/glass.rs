//! OS のガラスより下の面と、手前の面に、描画命令を分ける。
//!
//! ガラスの中身と、手前の面に描いたものに重なる命令は手前に、ほかは下に置く。重ならない命令は
//! 順番を入れ替えても見た目が変わらないので、後のガラスの背景は下の面に残り、ぼかして見える。

use ruvo_platform::{Color, Command, NodeId, Rect, Scene, Size, Transform};

use super::extent::drawn;
use super::geometry::Geometry;
use super::{Frame, Painter, blend, boxes};
use crate::tree::Node;

/// 変形や切り抜きは上下両方に適用する。塗る命令は片方だけが所有する。
#[derive(PartialEq)]
enum Destination {
	Main,
	Top,
	Both,
	Child(usize),
}

/// どちらの面に描くかだけを先に記録する。命令の移動は全体の描画が終わってから行う。
#[derive(Default)]
pub struct Layers {
	destinations: Vec<Destination>,
	/// 手前の面が使っている範囲と、その範囲を使うガラスのまとまり。
	occupied: Vec<(Rect, Option<NodeId>)>,
	geometry: Geometry,
}

impl Layers {
	/// この位置から後ろがまだ振り分け前なら、移動する画面に命令を取り出してもよい。
	pub(super) fn unrouted_from(&self, start: usize) -> bool {
		start >= self.destinations.len()
	}

	/// `rect` が手前の面の使っている範囲に重なるか。同じまとまりのガラス同士は、重ねても OS が
	/// つなげるので数えない。
	fn overlaps(&self, rect: &Rect, group: Option<NodeId>) -> bool {
		self.occupied.iter().any(|(used, owner)| {
			let both = used.intersect(rect);
			let together = group.is_some() && *owner == group;

			!together && both.width > 0.0 && both.height > 0.0
		})
	}

	/// ガラスの範囲を、手前の面が使う範囲にする。
	fn claim(&mut self, rect: Rect, group: Option<NodeId>) {
		self.occupied.push((rect, group));
	}

	/// 新しい命令の行き先を決める。`inside` はガラスの中身で、必ず手前に置く。
	fn route(&mut self, commands: &[Command], inside: bool, group: Option<NodeId>) {
		for command in commands.iter().skip(self.destinations.len()) {
			let Some(rect) = drawn(command) else {
				self.geometry.update(command);
				self.destinations.push(Destination::Both);
				continue;
			};
			let rect = self.geometry.visible(rect);

			if inside || self.overlaps(&rect, None) {
				self.occupied.push((rect, group));
				self.destinations.push(Destination::Top);
			} else {
				self.destinations.push(Destination::Main);
			}
		}
	}

	/// ガラスも手前の描画もなければ、前回から使い回している命令列をそのまま返す。
	pub(super) fn finish(
		mut self,
		commands: Vec<Command>,
		children: &mut [(NodeId, Scene)],
	) -> (Vec<Command>, Vec<Command>) {
		if self.occupied.is_empty() {
			return (commands, Vec::new());
		}

		self.route(&commands, false, None);

		let has_top = self.destinations.contains(&Destination::Top);

		if !has_top && children.is_empty() {
			return (commands, Vec::new());
		}

		let mut top = Vec::new();
		let main = commands
			.into_iter()
			.zip(self.destinations)
			.filter_map(|(command, destination)| match destination {
				Destination::Main => Some(command),
				Destination::Top => {
					top.push(command);
					None
				}
				Destination::Child(index) => {
					children[index].1.commands.push(command);
					None
				}
				Destination::Both => {
					if has_top {
						top.push(command.clone());
					}

					Some(command)
				}
			})
			.collect();

		for (_, scene) in children {
			scene.commands.push(Command::PopTransform);
		}

		(main, top)
	}
}

impl Painter<'_> {
	/// ガラスのまとまりを描く間だけ、子の行き先と結合距離を切り替える。
	pub(super) fn glass_contents(&mut self, id: NodeId, node: &Node, rect: Rect, frame: Frame) {
		let is_glass = self.glass(id, node, rect);
		let outer = self.glass_container;
		let spacing = node
			.element()
			.and_then(|element| element.text("data-glass-container"));

		let mut held = None;
		let own_group = spacing.is_some() && !self.native_glass;

		if let Some(spacing) = spacing {
			let spacing = spacing.parse().unwrap_or(0.0);

			self.glass_container = Some((id, spacing));

			if own_group {
				let group = blend::Group::new(id, spacing, self.commands.len());

				held = self.blend.replace(group);
			}
		}

		let start = self.commands.len();
		let overlays = self.overlays.len();

		self.contents(id, node, rect, frame);

		if own_group {
			let finished = std::mem::replace(&mut self.blend, held);

			if let Some(group) = finished {
				self.blend_finish(group);
			}
		}

		self.glass_container = outer;

		if is_glass {
			let group = self.glass_container.map(|(node, _)| node);

			self.layers.route(&self.commands, true, group);

			// OS の子部品や別のガラスは、画像と一緒に動かせない。
			if overlays == self.overlays.len() && self.glass_children.is_some() {
				self.embed_glass(id, node, rect, start);
			}

			self.glass = None;
		}
	}

	/// ガラス内部の命令だけを小さな透過面に移す。位置と重なりの判定は元の画面で済ませておく。
	fn embed_glass(&mut self, id: NodeId, node: &Node, rect: Rect, start: usize) {
		let Some(element) = node.element() else {
			return;
		};
		let commands = &self.commands[start..];
		let scale = self.viewport.scale;

		// 祖先の効果や背景の読み取りが必要な場合と、枠が画面より大きい場合は従来の面に残す。
		if element.text("data-glass-interactive").is_none()
			|| element.text("data-over-native").is_some()
			|| rect.width > self.viewport.width
			|| rect.height > self.viewport.height
			|| self.controls.filters != 0
			|| self.overlays.alpha() != 1.0
			|| self.overlays.transform().affine() != Some(Transform::IDENTITY)
			|| !commands.iter().any(|command| drawn(command).is_some())
			|| commands
				.iter()
				.any(|command| matches!(command, Command::Backdrop { .. }))
		{
			return;
		}

		let Some(children) = &mut self.glass_children else {
			return;
		};
		let index = children.len();
		let size = Size {
			width: rect.width,
			height: rect.height,
		};
		let shift = Transform::translate(-rect.x, -rect.y);
		let scene = Scene {
			size,
			scale,
			background: Color::TRANSPARENT,
			commands: vec![Command::PushTransform(shift)],
		};

		children.push((id, scene));

		for destination in &mut self.layers.destinations[start..] {
			*destination = Destination::Child(index);
		}
	}

	/// `data-glass` を持つ要素を OS のガラスにする。
	///
	/// 手前の面に描いたものに重なるガラスは、順番が崩れるので Ruvo が描く。
	fn glass(&mut self, id: NodeId, node: &Node, rect: Rect) -> bool {
		let style = &node.style;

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
		let shown = self.overlays.shown(rect, screen);

		// 画面外のガラスでは命令を確定しない。移動中の画面ごと手前の面へ移せる。
		if shown.width <= 0.0 || shown.height <= 0.0 {
			return false;
		}

		// OS の部品 (タブバーのアクセサリー) がガラスを描く要素は、ガラスを足さず、中身だけを手前に置く。
		if element.text("data-over-native").is_some() {
			self.layers.route(&self.commands, false, None);
			self.layers.claim(shown, None);
			self.glass = Some(id);
			return true;
		}

		self.layers.route(&self.commands, false, None);

		if self
			.layers
			.overlaps(&shown, self.glass_container.map(|(node, _)| node))
		{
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

		self.layers
			.claim(shown, self.glass_container.map(|(node, _)| node));
		self.glass = Some(id);
		true
	}
}
