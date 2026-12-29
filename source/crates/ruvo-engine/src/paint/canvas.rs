//! `canvas` 要素の図形を、すべてのホストが持つ描画命令に変える。
//!
//! 曲線と多角形は、すべての描画先に共通のパスの命令で描く。

use ruvo_platform::{
	Brush, Color, Command, Paragraph, Point, Rect, RoundedRect, Size, Span, TextAlign, Transform,
};

use super::{Painter, boxes};
use crate::canvas::{Align, Item, Paint, Shape};
use crate::css::style::Style;
use crate::tree::{ImageState, Node, Tree};

impl Painter<'_> {
	/// 図形を書かれた順に描く。余白の内側からはみ出した部分は見せない。
	pub(super) fn canvas(&mut self, node: &Node, style: &Style, rect: Rect) {
		let Some(element) = node.element() else {
			return;
		};

		if element.drawing.is_empty() {
			return;
		}

		let area = boxes::content_shape(node, style, rect);

		self.commands.push(Command::PushClip(area));

		for item in &element.drawing {
			self.canvas_item(item, node, style, area.rect);
		}

		self.commands.push(Command::PopClip);
	}

	/// 図形を1つ描く。
	fn canvas_item(&mut self, item: &Item, node: &Node, style: &Style, area: Rect) {
		if item.opacity <= 0.0 {
			return;
		}

		let faded = item.opacity < 1.0;

		if faded {
			self.commands.push(Command::PushOpacity(item.opacity));
		}

		match &item.shape {
			Shape::Box {
				shape,
				fill,
				stroke,
			} => {
				let shape = moved(shape, area);

				if let Some(paint) = fill {
					let origin = Point {
						x: area.x,
						y: area.y,
					};
					let brush = paint.brush(style.color(), origin);

					if is_visible(&brush) {
						self.commands.push(Command::Fill { shape, brush });
					}
				}

				if let Some((ink, width)) = stroke {
					self.edge(shape, *width, ink.color(style.color()));
				}
			}
			Shape::Path { .. } => self.canvas_path(&item.shape, style, area),
			Shape::Text { .. } => self.canvas_text(&item.shape, style, area),
			Shape::Image { source, shape } => {
				let shape = moved(shape, area);

				if let Some(image) = image_of(self.tree, node, source) {
					self.picture(image, shape.rect, shape);
				}
			}
		}

		if faded {
			self.commands.push(Command::PopOpacity);
		}
	}

	/// 図形の辺を中央とする線を引く。
	fn edge(&mut self, shape: RoundedRect, width: f32, color: Color) {
		if width <= 0.0 || color.is_transparent() {
			return;
		}

		let half = width / 2.0;
		let outer = grown(&shape, half);

		// 線が太くて内側が残らなければ、全体を塗る。
		if shape.rect.width <= width || shape.rect.height <= width {
			return self.fill(outer, color);
		}

		self.commands.push(Command::Ring {
			outer,
			inner: grown(&shape, -half),
			color,
		});
	}

	/// 直線と曲線の形を描く。
	///
	/// 座標は書き換えず、変形で画面の中の位置に合わせる。大きなパスを描くたびに写さずに済む。
	fn canvas_path(&mut self, shape: &Shape, style: &Style, area: Rect) {
		let Shape::Path {
			path,
			rule,
			fill,
			stroke,
		} = shape
		else {
			return;
		};
		let brush_of = |paint: &Paint| paint.brush(style.color(), Point::default());

		self.commands
			.push(Command::PushTransform(Transform::translate(area.x, area.y)));

		if let Some(brush) = fill.as_ref().map(brush_of).filter(is_visible) {
			self.commands.push(Command::Path {
				path: path.clone(),
				rule: *rule,
				brush,
			});
		}

		if let Some((paint, stroke)) = stroke
			&& stroke.width > 0.0
		{
			let brush = brush_of(paint);

			if is_visible(&brush) {
				self.commands.push(Command::Stroke {
					path: path.clone(),
					stroke: stroke.clone(),
					brush,
				});
			}
		}

		self.commands.push(Command::PopTransform);
	}

	/// 文字を描く。図形と位置がずれないよう、OSの文字サイズの倍率は掛けない。
	fn canvas_text(&mut self, shape: &Shape, style: &Style, area: Rect) {
		let Shape::Text {
			at,
			text,
			ink,
			size,
			weight,
			align,
		} = shape
		else {
			return;
		};
		let mut font = style.text.font.clone();

		font.color = ink.color(style.color());

		if let Some(size) = size {
			// 要素の文字の大きさに合わせた行の高さは、別の大きさでは使えない。
			font.size = *size;
			font.line_height = None;
		}

		if let Some(weight) = weight {
			font.weight = *weight;
		}

		if text.is_empty() || font.size <= 0.0 || font.color.is_transparent() {
			return;
		}

		// 位置は行ごとに合わせるので、始まりにそろえない文字は、1行ずつ配置する。
		let lines: Vec<&str> = match align {
			Align::Start => vec![text],
			Align::Center | Align::End => text.split('\n').collect(),
		};
		let mut at = offset(*at, area);

		for line in lines {
			let paragraph = Paragraph {
				spans: vec![Span {
					// Webの Canvas と同じく、タブを空白として描く。
					text: line.replace('\t', " "),
					style: font.clone(),
				}],
				align: TextAlign::Start,
				rtl: false,
				wrap: false,
				ellipsis: false,
				max_lines: None,
				tabs: ruvo_platform::Tabs::default(),
				boxes: Vec::new(),
			};
			let layout = self.text.layout(&paragraph, None);
			let size = layout.size();
			let shift = match align {
				Align::Start => 0.0,
				Align::Center => size.width / 2.0,
				Align::End => size.width,
			};
			let origin = Point {
				x: at.x - shift,
				y: at.y,
			};

			layout.draw(origin, &mut self.commands);
			at.y += size.height;
		}
	}
}

/// 描いて見える塗り方かを返す。
fn is_visible(brush: &Brush) -> bool {
	!matches!(brush, Brush::Solid(color) if color.is_transparent())
}

/// 要素の中の点を、画面の中の点にする。
fn offset(point: Point, area: Rect) -> Point {
	Point {
		x: point.x + area.x,
		y: point.y + area.y,
	}
}

/// 要素の中の図形を、画面の中へ移す。
fn moved(shape: &RoundedRect, area: Rect) -> RoundedRect {
	RoundedRect {
		rect: shape.rect.offset(area.x, area.y),
		..*shape
	}
}

/// 図形を外側へ広げる。負の値なら縮める。角の丸くない図形は、角を尖らせたままにする。
fn grown(shape: &RoundedRect, by: f32) -> RoundedRect {
	let rect = shape.rect;

	RoundedRect {
		rect: Rect::new(
			rect.x - by,
			rect.y - by,
			rect.width + by * 2.0,
			rect.height + by * 2.0,
		),
		radii: shape.radii.map(|radius| match radius == Size::default() {
			true => radius,
			false => Size {
				width: (radius.width + by).max(0.0),
				height: (radius.height + by).max(0.0),
			},
		}),
	}
}

/// 読み込みの済んだ画像を返す。SDKは、使う画像を見えない `image` として中に置く。
fn image_of<'a>(tree: &'a Tree, node: &Node, source: &str) -> Option<&'a ImageState> {
	node.children.iter().find_map(|child| {
		let image = tree.get(*child)?.element()?.image.as_ref()?;

		(image.source == source && image.size.is_some()).then_some(image)
	})
}
