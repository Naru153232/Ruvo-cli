//! 影、背景、輪郭、画像の描画。枠線は [`super::border`] が描く。

use ruvo_platform::{Color, Command, Filter, Insets, Rect, RoundedRect, Size, Transform};

use super::{Painter, content_rect};
use crate::css::background::BoxArea;
use crate::css::style::{LineKind, ObjectFit, Style};
use crate::tree::{ImageState, Node};

/// 切り抜かない軸で、切り抜く形を枠の外へ広げる長さ。画面の大きさより十分に長い。
const FAR: f32 = 1e6;

/// 角丸の半径を、辺に収まるように縮めて返す。
pub(crate) fn outer_shape(style: &Style, rect: Rect) -> RoundedRect {
	let radii = style.paint.radius.map(|[across, down]| Size {
		width: across.resolve(rect.width).max(0.0),
		height: down.resolve(rect.height).max(0.0),
	});

	RoundedRect { rect, radii }.fitted()
}

/// 枠線の内側の形を返す。
pub(super) fn inner_shape(style: &Style, rect: Rect) -> RoundedRect {
	inset(outer_shape(style, rect), style.layout.border_insets())
}

/// 中身を切り抜く形を返す。切り抜かなければ `None`。
///
/// 片方の軸だけを切り抜くときは、もう一方へ十分に広げ、CSS の仕様どおり角を丸めない。
pub(crate) fn clip_shape(style: &Style, rect: Rect) -> Option<RoundedRect> {
	let inner = inner_shape(style, rect);
	let Rect {
		x,
		y,
		width,
		height,
	} = inner.rect;

	match style.layout.clip_axes() {
		[true, true] => Some(inner),
		[true, false] => Some(Rect::new(x, y - FAR, width, height + 2.0 * FAR).into()),
		[false, true] => Some(Rect::new(x - FAR, y, width + 2.0 * FAR, height).into()),
		[false, false] => None,
	}
}

/// 枠線と余白の内側の形を返す。
pub(super) fn content_shape(node: &Node, style: &Style, rect: Rect) -> RoundedRect {
	let [top, right, bottom, left] = node.layout.padding;
	let padding = Insets {
		top,
		right,
		bottom,
		left,
	};

	inset(inner_shape(style, rect), padding)
}

/// 角丸の形を内側へ縮める。負の値なら広げる。
pub(super) fn inset(shape: RoundedRect, by: Insets) -> RoundedRect {
	let sides = [
		(by.left, by.top),
		(by.right, by.top),
		(by.right, by.bottom),
		(by.left, by.bottom),
	];

	RoundedRect {
		rect: shape.rect.inset(by),
		radii: std::array::from_fn(|corner| {
			let (radius, (across, down)) = (shape.radii[corner], sides[corner]);

			Size {
				width: shrink(radius.width, across),
				height: shrink(radius.height, down),
			}
		}),
	}
}

/// 半径を `by` だけ縮める。負の値なら広げる。
fn shrink(radius: f32, by: f32) -> f32 {
	if radius <= 0.0 {
		return 0.0;
	}

	// 小さい角を大きく広げるときは、尖った角に近づける。式はCSSの仕様による。
	let ratio = match radius < -by {
		true => 1.0 - (1.0 + radius / by).powi(3),
		false => 1.0,
	};

	(radius - by * ratio).max(0.0)
}

/// 枠線を通して背景が見えるかを返す。
pub(super) fn shows_below_border(style: &Style) -> bool {
	(0..4).any(|side| {
		let color = style.paint.border_color[side].unwrap_or(style.color());

		style.layout.border[side] > 0.0
			&& (color.a < 1.0 || style.layout.border_line[side].kind.has_gaps())
	})
}

/// 背景を塗る形を返す。
///
/// 角の縁では、枠線と背景が同じ画素を半分ずつ塗るので、背景の色が線になって見える。
/// 不透明な枠線の下では、枠線の太さの半分だけ縮めて避ける。
fn background_shape(style: &Style, shape: RoundedRect) -> RoundedRect {
	if shape.is_sharp() || shows_below_border(style) {
		return shape;
	}

	let Insets {
		top,
		right,
		bottom,
		left,
	} = style.layout.border_insets();

	inset(
		shape,
		Insets {
			top: top / 2.0,
			right: right / 2.0,
			bottom: bottom / 2.0,
			left: left / 2.0,
		},
	)
}

/// 四辺に同じ幅を持つ値を作る。
fn even(width: f32) -> Insets {
	Insets {
		top: width,
		right: width,
		bottom: width,
		left: width,
	}
}

impl Painter<'_> {
	/// 要素の影、背景、枠線を描く。輪郭は中身の後に [`Self::outline`] で描く。
	pub(super) fn decorations(&mut self, node: &Node, style: &Style, rect: Rect) {
		let shape = outer_shape(style, rect);

		if !style.paint.backdrop_filter.is_empty() {
			self.commands.push(Command::Backdrop {
				shape,
				filters: style.paint.backdrop_filter.clone(),
				outline: None,
			});
		}

		for shadow in style.paint.shadows.iter().rev() {
			let spread = inset(shape, even(-shadow.spread));

			self.commands.push(Command::Shadow {
				shape: RoundedRect {
					rect: spread.rect.offset(shadow.x, shadow.y),
					..spread
				},
				blur: shadow.blur,
				color: shadow.color,
				cutout: Some(shape),
			});
		}

		let ground = background_shape(style, shape);
		let is_root = node.parent.is_none();

		// 移り変わり中の画面は、下の画面が透けないように後ろの色で塗る。
		if style.paint.page_fill && style.paint.background.a <= 0.0 {
			let behind = (node.parent.into_iter())
				.flat_map(|parent| self.tree.path(parent))
				.map(|id| self.tree.nodes[&id].style.paint.background)
				.find(|color| color.a > 0.0);

			self.fill(ground, behind.unwrap_or(Color::WHITE));
		}

		// 文字の形に切り抜く背景の、最初の命令の位置。
		let mut masked = None;

		// 不透明な根の色は、画面全体を塗る色として渡している。
		if !(is_root && style.paint.background.a >= 1.0) {
			let clip = (style.paint.backgrounds.as_ref())
				.map_or(BoxArea::Border, |backgrounds| backgrounds.color_clip());
			let area = match clip {
				BoxArea::Border | BoxArea::Text => ground,
				BoxArea::Padding => inner_shape(style, rect),
				BoxArea::Content => content_shape(node, style, rect),
			};

			masked = (clip == BoxArea::Text).then_some(self.commands.len());
			self.fill(area, style.paint.background);
		}

		self.backgrounds(node, style, rect, ground, masked);

		self.border(style, shape);
	}

	/// 要素の輪郭を描く。
	pub(super) fn outline(&mut self, style: &Style, rect: Rect) {
		if let Some(outline) = style.paint.outline {
			let inner = inset(outer_shape(style, rect), even(-outline.offset));
			let outer = inset(inner, even(-outline.width));

			match style.paint.outline_line.kind {
				LineKind::Solid => self.ring(outer, inner, outline.color),
				kind => self.lines(outer, [outline.width; 4], [outline.color; 4], [kind; 4]),
			}
		}
	}

	/// 2つの形の間を塗る。
	pub(super) fn ring(&mut self, outer: RoundedRect, inner: RoundedRect, color: Color) {
		if !color.is_transparent() {
			self.commands.push(Command::Ring {
				outer,
				inner,
				color,
			});
		}
	}

	/// 画像を `object-fit` に従って描く。
	pub(super) fn image(&mut self, node: &Node, style: &Style, rect: Rect) {
		let image = node.element().and_then(|element| element.image.as_ref());
		let Some((image, size)) = image.and_then(|image| Some((image, image.size?))) else {
			return;
		};
		let area = content_rect(node, rect);
		let tint = style.paint.tint_color;

		if let Some(color) = tint {
			self.commands
				.push(Command::PushFilter(vec![tint_filter(color)]));
		}

		self.fitted_image(node, style, image, size, area, rect);

		if tint.is_some() {
			self.commands.push(Command::PopFilter);
		}
	}

	/// 枠の中で画像を置く位置を決めて描く。
	fn fitted_image(
		&mut self,
		node: &Node,
		style: &Style,
		image: &ImageState,
		size: Size,
		area: Rect,
		rect: Rect,
	) {
		// `svg` 要素の文書は中身の枠と同じ比で作ってあり、`object-fit` は効かない。
		if node.tag() == "svg" {
			if image.is_requested() {
				self.picture(image, area, content_shape(node, style, rect));
			}

			return;
		}

		let (across, down) = (area.width / size.width, area.height / size.height);
		let scale = match style.paint.object_fit {
			ObjectFit::Fill if !image.keeps_ratio => None,
			ObjectFit::Fill | ObjectFit::Contain => Some(across.min(down)),
			ObjectFit::Cover => Some(across.max(down)),
			ObjectFit::None => Some(1.0),
			ObjectFit::ScaleDown => Some(across.min(down).min(1.0)),
		};
		let target = scale.map_or(area, |scale| {
			let (width, height) = (size.width * scale, size.height * scale);

			Rect::new(
				area.x + (area.width - width) / 2.0,
				area.y + (area.height - height) / 2.0,
				width,
				height,
			)
		});

		self.picture(image, target, content_shape(node, style, rect));
	}

	/// 画像全体を `target` に合わせ、`clip` の内側だけを描く。
	pub(super) fn picture(&mut self, image: &ImageState, target: Rect, clip: RoundedRect) {
		let (Some(vector), Some(size)) = (&image.vector, image.frame.or(image.size)) else {
			self.commands.push(Command::Image {
				id: image.shown.unwrap_or(image.id),
				rect: target,
				clip,
			});
			return;
		};
		let fitted = Transform::translate(target.x, target.y).then_inner(&Transform::scale(
			target.width / size.width,
			target.height / size.height,
		));

		self.commands.push(Command::PushClip(clip));
		self.commands.push(Command::PushTransform(fitted));
		self.commands.extend(vector.commands.iter().cloned());
		self.commands.push(Command::PopTransform);
		self.commands.push(Command::PopClip);
	}
}

/// 色を `color` に置き換え、透け具合は元の画像に `color` の分を掛ける色の行列。
fn tint_filter(color: Color) -> Filter {
	let mut matrix = [0.0; 20];

	matrix[4] = color.r;
	matrix[9] = color.g;
	matrix[14] = color.b;
	matrix[18] = color.a;
	Filter::Matrix(matrix)
}
