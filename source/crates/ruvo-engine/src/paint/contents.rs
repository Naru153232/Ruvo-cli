//! 要素の背景、普通の並び、前後の段、輪郭とスクロールバーを重なり順に描く。

use ruvo_platform::{NodeId, Point, Rect};

use super::rows::Window;
use super::stacking::Layer;
use super::{Frame, Painter, Step, fixed_origin, visible};
use crate::css::style::Display;
use crate::tree::Node;

impl Painter<'_> {
	/// 背景と枠線、中身を描く。はみ出しを隠す指定があれば切り抜く。
	///
	/// 重ね合わせの範囲を作る要素では、奥から、負の `z-index` の段、普通の並び、残りの段の順に描く。
	pub(super) fn contents(&mut self, id: NodeId, node: &Node, rect: Rect, frame: Frame) {
		let style = &node.style;
		let layers = match self.stacking.is_context(id) {
			true => self.stacking.layers(id),
			false => Default::default(),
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
		if !style.text.hidden && self.glass != Some(id) && !self.blend_defer(id, rect) {
			self.decorations(node, style, rect);
		}

		for layer in behind {
			self.layer(frame, layer, &mut steps);
		}

		own.push((id, true));
		self.align(frame, &own, &mut steps);

		let origin = steps[steps.len() - 1].origin;
		let clip = steps.iter().rev().find_map(|step| step.clip);

		self.in_flow(id, node, rect, origin, clip);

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

	/// 段落と部品、普通の並びの子を、切り抜きの内側に描く。
	fn in_flow(&mut self, id: NodeId, node: &Node, rect: Rect, origin: Point, clip: Option<Rect>) {
		let style = &node.style;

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

		let bounds = clip.or((self.displaced == 0).then_some(self.bounds));

		for &child in self
			.stacking
			.in_flow(id, Window::Paint(origin.y, bounds))
			.iter()
		{
			self.child(child, origin, clip);
		}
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

		if clip.is_some_and(|clip| !may_show(clip, false)) {
			return;
		}

		// 親が切り抜かない要素にも、画面の外は描かない。外側のスクロールの中の子孫がこれに当たる。
		if self.displaced == 0 && !may_show(self.bounds, true) {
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

		// 高さを測っている標準シートは背面の部品を隠さず、描画と OS の部品の作成を待つ。
		if node
			.element()
			.is_some_and(|element| element.flag("data-sheet-measuring"))
		{
			return;
		}

		let at = fixed_origin(self.tree, layer.id);
		let size = node.layout.rect;

		self.leave(0, steps);
		let popover = node
			.element()
			.and_then(|element| element.text("data-popover-overlay"));

		if popover == Some("true") {
			// 全画面の透明な背景は操作だけを遮る。面と矢印に重なる部品は従来どおり隠す。
			self.overlays.block_behind();

			for child in &node.children {
				let rect = self.tree.nodes[child].layout.rect;

				self.overlays.begin_fixed(rect.offset(at.x, at.y));
			}
		} else {
			self.overlays
				.begin_fixed(Rect::new(at.x, at.y, size.width, size.height));
		}

		self.node(layer.id, at, None);
	}
}
