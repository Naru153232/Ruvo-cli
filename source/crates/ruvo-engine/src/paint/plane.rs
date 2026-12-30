//! 要素を奥行き順に描き、平面ごとの変形、濃さ、効果と移動範囲を管理する。

use ruvo_platform::{Command, NodeId, Point, Rect, Transform};

use super::{Frame, Painter, depth, extent};
use crate::css::style::{Display, Style};
use crate::space::Space;

impl Painter<'_> {
	/// 要素を、枠の左上を `at` に置いて描く。`frame` は、外側の切り抜きを中で開き直すときに渡す。
	///
	/// 奥行きがあれば、同じ空間にある子孫と合わせて、奥の平面から順に描く。
	pub(super) fn node(&mut self, id: NodeId, at: Point, frame: Option<Frame>) {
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
		let style = &node.style;
		let size = node.layout.rect;

		if style.layout.display == Display::None || style.paint.opacity <= 0.0 {
			return;
		}

		self.blend_child(node.parent);

		let transformed = style.paint.has_transform() || space.is_some();
		let at = if transformed { at } else { self.snap_point(at) };
		let moving = match space {
			Some(_) => None,
			None => self.moving_screen(id, style, size),
		};
		let sheet = self.begin_transform(style, at, size, space);
		let faded = style.paint.opacity < 1.0;
		let filtered = !style.paint.filter.is_empty();
		let rect = Rect::new(at.x, at.y, size.width, size.height);
		let rect = if transformed { rect } else { self.snap(rect) };
		let frame = frame.unwrap_or(Frame { root: id, at, rect });

		self.displaced += usize::from(transformed || filtered);
		self.begin_effects(style);

		let masked = self.begin_mask(node, style, rect);
		let clipped = self.begin_clip_path(node, style, rect);

		self.begin_filter(style);
		// OS の操作部品は、四角形の外側しか隠せない。
		self.controls.filters += usize::from(masked || clipped);

		let inner = self.commands.len();

		if !self.control(id, node, style, rect) {
			self.glass_contents(id, node, rect, frame);
			self.control_drawn(id);
		}

		let inner = inner..self.commands.len();

		self.displaced -= usize::from(transformed || filtered);
		self.controls.filters -= usize::from(masked || clipped);
		self.end_filter(filtered);

		if clipped {
			self.commands.push(Command::PopClip);
			self.overlays.pop_clip();
		}

		if masked {
			self.commands.push(Command::PopMask);
		}

		self.end_effects(faded);

		if transformed {
			self.end_transform(sheet);
		}

		if let Some(found) = moving {
			self.finish_moving(found, inner);
		}
	}

	/// 変形があれば、描画命令と OS の表示の両方に掛ける。射影の範囲は描き終えてから決める。
	fn begin_transform(
		&mut self,
		style: &Style,
		at: Point,
		size: Rect,
		space: Option<&Space>,
	) -> Option<usize> {
		let moved = match space {
			Some(space) => space.flatten(),
			None if style.paint.has_transform() => {
				let own = style
					.paint
					.flat_matrix(size.width, size.height)
					.unwrap_or_default();

				Transform::translate(at.x, at.y)
					.then_inner(&own)
					.then_inner(&Transform::translate(-at.x, -at.y))
					.into()
			}
			None => return None,
		};

		self.overlays.push_transform(&moved);

		if let Some(moved) = moved.affine() {
			self.commands.push(Command::PushTransform(moved));
			return None;
		}

		let start = self.commands.len();

		self.commands.push(Command::PushProjection {
			area: Rect::default(),
			matrix: moved,
		});
		Some(start)
	}

	/// 射影する面の大きさを確定し、元の座標に戻す。
	fn end_transform(&mut self, sheet: Option<usize>) {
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

	/// 濃さを開く。
	fn begin_effects(&mut self, style: &Style) {
		if style.paint.opacity < 1.0 {
			self.commands
				.push(Command::PushOpacity(style.paint.opacity));
			self.overlays.push_opacity(style.paint.opacity);
		}
	}

	/// 効果を開き、その中では OS の操作部品を Ruvo で描く。
	fn begin_filter(&mut self, style: &Style) {
		if !style.paint.filter.is_empty() {
			self.commands
				.push(Command::PushFilter(style.paint.filter.clone()));
			self.controls.filters += 1;
		}
	}

	/// 効果を閉じる。
	fn end_filter(&mut self, filtered: bool) {
		if filtered {
			self.controls.filters -= 1;
			self.commands.push(Command::PopFilter);
		}
	}

	/// 濃さを閉じる。
	fn end_effects(&mut self, faded: bool) {
		if faded {
			self.commands.push(Command::PopOpacity);
			self.overlays.pop_opacity();
		}
	}
}
