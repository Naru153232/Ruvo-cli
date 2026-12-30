//! `background-clip: text` の、文字の形による背景の切り抜き。

use std::sync::Arc;

use ruvo_platform::{Color, Command, Point, Rect, TextLayout, Transform, recolor, remove_shadows};

use super::Painter;
use super::boxes::clip_shape;
use crate::css::style::Display;
use crate::text::Run;
use crate::tree::Node;

/// 段落の文字と線の形を、不透明な1色で加える。影は形に含めない。
fn add_text(layout: &dyn TextLayout, at: Point, shapes: &mut Vec<Command>) {
	let mut own = Vec::new();

	layout.draw(at, &mut own);
	remove_shadows(&mut own);

	for command in &mut own {
		recolor(command, Color::BLACK);
	}

	shapes.append(&mut own);
}

impl Painter<'_> {
	/// `start` から後に描いた背景を、要素の文字の形に切り抜く。`rect` は要素の枠。
	pub(super) fn clip_to_text(&mut self, node: &Node, rect: Rect, start: usize) {
		if self.commands.len() == start {
			return;
		}

		let mut shapes = Vec::new();

		// 文中の要素の背景は枠の中だけに描くので、段落の文字をすべて形に使える。
		match &self.inline_text {
			Some((layout, at)) => add_text(layout.as_ref(), *at, &mut shapes),
			None => {
				let at = Point {
					x: rect.x,
					y: rect.y,
				};

				self.text_shapes(node, at, &mut shapes);
			}
		}

		// 文字がなければ、背景は見えない。
		if shapes.is_empty() {
			self.commands.truncate(start);
			return;
		}

		(self.commands).insert(start, Command::PushMask(Arc::new(shapes)));
		self.commands.push(Command::PopMask);
	}

	/// 枠の左上を `at` に置いた要素と子孫の、文字の形を集める。
	fn text_shapes(&self, node: &Node, at: Point, shapes: &mut Vec<Command>) {
		let scroll = node.layout.offset();
		let origin = Point {
			x: at.x - scroll.x,
			y: at.y - scroll.y,
		};
		let is_shown = |run: &&Run| {
			let mut sources = run.sources.iter();

			sources.any(|(id, _)| (self.tree.get(*id)).is_some_and(|node| !node.style.text.hidden))
		};

		for run in node.layout.runs.iter().filter(is_shown) {
			let place = Point {
				x: origin.x + run.rect.x,
				y: origin.y + run.rect.y,
			};

			if let Some(layout) = &run.shown {
				add_text(layout.as_ref(), self.snap_point(place), shapes);
			}
		}

		for child in &node.children {
			let child = &self.tree.nodes[child];
			let style = &child.style;

			if child.element().is_none()
				|| style.layout.display == Display::None
				|| style.paint.opacity <= 0.0
			{
				continue;
			}

			let place = child.layout.rect;
			let at = Point {
				x: origin.x + place.x,
				y: origin.y + place.y,
			};

			self.child_shapes(child, at, shapes);
		}
	}

	/// 子の文字の形を、子の変形と切り抜きの内側に加える。
	fn child_shapes(&self, child: &Node, at: Point, shapes: &mut Vec<Command>) {
		let style = &child.style;
		let size = child.layout.rect;
		let moved = (style.paint.has_transform())
			.then(|| style.paint.flat_matrix(size.width, size.height))
			.flatten();
		let at = match style.paint.has_transform() {
			true => at,
			false => self.snap_point(at),
		};
		let clip = clip_shape(style, Rect::new(at.x, at.y, size.width, size.height));
		let start = shapes.len();

		if let Some(own) = &moved {
			shapes.push(Command::PushTransform(
				Transform::translate(at.x, at.y)
					.then_inner(own)
					.then_inner(&Transform::translate(-at.x, -at.y)),
			));
		}

		if let Some(clip) = clip {
			shapes.push(Command::PushClip(clip));
		}

		let inner = shapes.len();

		self.text_shapes(child, at, shapes);

		// 文字のない子には、変形と切り抜きも残さない。
		if shapes.len() == inner {
			shapes.truncate(start);
			return;
		}

		if clip.is_some() {
			shapes.push(Command::PopClip);
		}

		if moved.is_some() {
			shapes.push(Command::PopTransform);
		}
	}
}
