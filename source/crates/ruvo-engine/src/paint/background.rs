//! 背景の画像とグラデーションの描画。

use ruvo_platform::{Brush, Command, Insets, Point, Rect, RoundedRect, Size};

use super::Painter;
use super::boxes::{content_shape, inner_shape, outer_shape, shows_below_border};
use crate::css::background::{
	Attachment, BackgroundImage, BackgroundSize, BoxArea, Gradient, GradientLine, Layer,
	RadialSize, Repeat,
};
use crate::css::style::Style;
use crate::tree::Node;

/// 1枚の画像を並べる数の上限。細かい模様を広い枠に描くときに、命令が増えすぎるのを防ぐ。
const MAX_TILES: usize = 10_000;

/// 1つの軸での、画像の並べ方。
#[derive(Clone, Copy)]
struct Track {
	start: f32,
	size: f32,
	/// 隣の画像の始まりまでの長さ。0 なら繰り返さない。
	step: f32,
}

impl Track {
	/// 置く範囲の中での並べ方を決める。`at` は、余った長さから始まりの位置を求める。
	fn new(repeat: Repeat, start: f32, length: f32, size: f32, at: impl Fn(f32) -> f32) -> Self {
		let count = (length / size).floor();
		let (offset, step) = match repeat {
			Repeat::Once => (at(length - size), 0.0),
			// 2つ以上収まらなければ、1つだけを指定の位置に置く。
			Repeat::Space if count < 2.0 => (at(length - size), 0.0),
			Repeat::Space => (0.0, size + (length - size * count) / (count - 1.0)),
			Repeat::Repeat | Repeat::Round => (at(length - size), size),
		};

		Self {
			start: start + offset,
			size,
			step,
		}
	}

	/// `from` から `to` までに見える画像の、始まりの位置を返す。
	fn starts(self, from: f32, to: f32) -> impl Iterator<Item = f32> + Clone {
		let (first, last) = match self.step > 0.0 {
			true => (
				((from - self.start - self.size) / self.step).floor() + 1.0,
				((to - self.start) / self.step).ceil() - 1.0,
			),
			false => (0.0, 0.0),
		};
		let count = (last - first + 1.0).max(0.0) as usize;

		(0..count.min(MAX_TILES)).map(move |index| self.start + (first + index as f32) * self.step)
	}

	/// 繰り返しを、`from` から `to` までを覆う1枚にまとめる。長さによって変わらない模様に使う。
	fn joined(self, from: f32, to: f32) -> Self {
		match self.step == self.size {
			true => Self {
				start: from,
				size: to - from,
				step: 0.0,
			},
			false => self,
		}
	}
}

impl Painter<'_> {
	/// 背景の画像を、奥から順に描く。`ground` は、枠線に隠れる分を除いた、枠の外側の形。
	/// `masked` は、文字の形に切り抜く背景の色をすでに描いていれば、その命令の位置。
	pub(super) fn backgrounds(
		&mut self,
		node: &Node,
		style: &Style,
		rect: Rect,
		ground: RoundedRect,
		mut masked: Option<usize>,
	) {
		let Some(backgrounds) = &style.paint.backgrounds else {
			return;
		};

		for layer in backgrounds.layers() {
			let clips_text = layer.clip == BoxArea::Text;

			// 続けて文字の形に切り抜く背景は、1度にまとめる。
			if let Some(start) = masked.take_if(|_| !clips_text) {
				self.clip_to_text(node, rect, start);
			}

			if clips_text {
				masked.get_or_insert(self.commands.len());
			}

			self.background_layer(node, style, rect, ground, &layer);
		}

		if let Some(start) = masked {
			self.clip_to_text(node, rect, start);
		}
	}

	/// 背景の画像を1枚描く。
	pub(super) fn background_layer(
		&mut self,
		node: &Node,
		style: &Style,
		rect: Rect,
		ground: RoundedRect,
		layer: &Layer<'_>,
	) {
		let picture = match layer.image {
			BackgroundImage::None => return,
			BackgroundImage::Gradient(_) => None,
			BackgroundImage::Url(url) => match self.tree.pictures.get(url) {
				Some(image) if image.size.is_some() => Some(image),
				// 読み込みが終わるまで、または失敗したときは描かない。
				_ => return,
			},
		};
		let inner = inner_shape(style, rect);
		let sees_border = layer.is_mask || shows_below_border(style);
		let shape = match layer.clip {
			BoxArea::Border if sees_border => outer_shape(style, rect),
			BoxArea::Border | BoxArea::Text => ground,
			BoxArea::Padding => inner,
			BoxArea::Content => content_shape(node, style, rect),
		};
		// 不透明な枠線の下は見えないので、そこを覆うためには繰り返さない。
		let seen = match layer.clip {
			BoxArea::Border if !sees_border => inner.rect,
			_ => shape.rect,
		};
		// 変形や効果がなければ、画面の外に並ぶ分は作らない。長い枠に模様を敷いても命令が増えず、
		// 上限の枚数を画面の外で使い切らない。
		let seen = match self.displaced {
			0 => seen.intersect(&Rect::new(
				0.0,
				0.0,
				self.viewport.width,
				self.viewport.height,
			)),
			_ => seen,
		};
		let area = self.positioning_area(node, style, rect, layer);
		let intrinsic = picture.and_then(|image| image.size);
		let Some((across, down)) = tracks(layer, area, intrinsic) else {
			return;
		};
		let (across, down) = match layer.image {
			BackgroundImage::Gradient(gradient) => joined(gradient, across, down, seen),
			_ => (across, down),
		};
		let columns = across.starts(seen.x, seen.right());
		let rows = down.starts(seen.y, seen.bottom());
		let mut tiles = rows
			.flat_map(|y| {
				columns
					.clone()
					.map(move |x| Rect::new(x, y, across.size, down.size))
			})
			.take(MAX_TILES)
			.map(|tile| self.snap(tile))
			.filter(|tile| tile.width > 0.0 && tile.height > 0.0)
			.collect::<Vec<_>>();

		if let [tile] = tiles.as_slice()
			&& tile.intersect(&seen) == seen
		{
			// 1枚で覆えるときは、切り抜かずに、見える形をそのまま塗る。
			let tile = *tile;

			match (layer.image, picture) {
				(BackgroundImage::Gradient(gradient), _) => self.commands.push(Command::Fill {
					shape,
					brush: brush(gradient, tile),
				}),
				(_, Some(image)) => self.picture(image, tile, shape),
				_ => {}
			}

			return;
		}

		if tiles.is_empty() {
			return;
		}

		self.commands.push(Command::PushClip(shape));

		for tile in tiles.drain(..) {
			match (layer.image, picture) {
				(BackgroundImage::Gradient(gradient), _) => self.commands.push(Command::Fill {
					shape: tile.into(),
					brush: brush(gradient, tile),
				}),
				(_, Some(image)) => self.picture(image, tile, tile.into()),
				_ => {}
			}
		}

		self.commands.push(Command::PopClip);
	}

	/// 位置と大きさの基準にする範囲を返す。
	fn positioning_area(&self, node: &Node, style: &Style, rect: Rect, layer: &Layer<'_>) -> Rect {
		if layer.attachment == Attachment::Fixed {
			return Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);
		}

		let mut inner = rect.inset(style.layout.border_insets());

		if layer.attachment == Attachment::Local && style.layout.scrolls() {
			// 中身の全体を基準にして、スクロールした分だけ動かす。
			let (offset, extent) = (node.layout.offset(), &node.layout.extent);

			inner.x -= offset.x;
			inner.y -= offset.y;
			inner.width = inner.width.max(extent.right - extent.left);
			inner.height = inner.height.max(extent.bottom - extent.top);
		}

		match layer.origin {
			BoxArea::Border | BoxArea::Text => rect,
			BoxArea::Padding => inner,
			BoxArea::Content => {
				let [top, right, bottom, left] = node.layout.padding;

				inner.inset(Insets {
					top,
					right,
					bottom,
					left,
				})
			}
		}
	}
}

/// 横と縦の並べ方を決める。大きさがなければ `None`。
fn tracks(layer: &Layer<'_>, area: Rect, intrinsic: Option<Size>) -> Option<(Track, Track)> {
	let Size { width, height } = tile_size(layer, area, intrinsic);

	if !(width > 0.0 && height > 0.0) {
		return None;
	}

	let fitted = |size: f32, length: f32| length / (length / size).round().max(1.0);
	let round = layer.repeat.map(|repeat| repeat == Repeat::Round);
	let has_auto = |axis: usize| match layer.size {
		BackgroundSize::Lengths(lengths) => lengths[axis].is_none() && intrinsic.is_some(),
		_ => false,
	};
	let mut size = Size {
		width: if round[0] {
			fitted(width, area.width)
		} else {
			width
		},
		height: if round[1] {
			fitted(height, area.height)
		} else {
			height
		},
	};

	// 一方だけを変えたときは、指定のないもう一方で縦横比を保つ。
	if round == [true, false] && has_auto(1) {
		size.height = height * size.width / width;
	} else if round == [false, true] && has_auto(0) {
		size.width = width * size.height / height;
	}

	let [x, y] = layer.position;

	Some((
		Track::new(layer.repeat[0], area.x, area.width, size.width, |free| {
			x.resolve(free)
		}),
		Track::new(layer.repeat[1], area.y, area.height, size.height, |free| {
			y.resolve(free)
		}),
	))
}

/// 画像1枚の大きさを求める。`intrinsic` は、画像そのものの大きさ。
fn tile_size(layer: &Layer<'_>, area: Rect, intrinsic: Option<Size>) -> Size {
	let whole = Size {
		width: area.width,
		height: area.height,
	};
	let scaled = |size: Size, by: f32| Size {
		width: size.width * by,
		height: size.height * by,
	};
	let fits = |size: Size| (area.width / size.width, area.height / size.height);

	match (layer.size, intrinsic) {
		(BackgroundSize::Cover, Some(size)) => {
			let (across, down) = fits(size);

			scaled(size, across.max(down))
		}
		(BackgroundSize::Contain, Some(size)) => {
			let (across, down) = fits(size);

			scaled(size, across.min(down))
		}
		(BackgroundSize::Cover | BackgroundSize::Contain, None) => whole,
		(BackgroundSize::Lengths([across, down]), _) => {
			let across = across.map(|length| length.resolve(area.width).max(0.0));
			let down = down.map(|length| length.resolve(area.height).max(0.0));

			match (across, down, intrinsic) {
				(Some(width), Some(height), _) => Size { width, height },
				(Some(width), None, Some(size)) => scaled(size, width / size.width),
				(None, Some(height), Some(size)) => scaled(size, height / size.height),
				(None, None, Some(size)) => size,
				(width, height, None) => Size {
					width: width.unwrap_or(area.width),
					height: height.unwrap_or(area.height),
				},
			}
		}
	}
}

/// 縦か横にだけ色が変わる模様は、変わらない向きの繰り返しを1枚にまとめる。
fn joined(gradient: &Gradient, across: Track, down: Track, seen: Rect) -> (Track, Track) {
	let GradientLine::Angle(angle) = gradient.line else {
		return (across, down);
	};
	let (sin, cos) = angle.sin_cos();

	if gradient.radial.is_some() || gradient.conic.is_some() {
		(across, down)
	} else if sin.abs() < 1e-4 {
		(across.joined(seen.x, seen.right()), down)
	} else if cos.abs() < 1e-4 {
		(across, down.joined(seen.y, seen.bottom()))
	} else {
		(across, down)
	}
}

/// 枠の大きさに合わせて、グラデーションの塗り方を作る。
fn brush(gradient: &Gradient, rect: Rect) -> Brush {
	if let Some(conic) = gradient.conic {
		return Brush::Conic {
			center: Point {
				x: rect.x + conic.at[0].resolve(rect.width),
				y: rect.y + conic.at[1].resolve(rect.height),
			},
			angle: conic.from,
			stops: gradient.stops_at(1.0, 1.0),
		};
	}

	match gradient.radial {
		Some(radial) => {
			let x = radial.at[0].resolve(rect.width);
			let y = radial.at[1].resolve(rect.height);
			let radii = match radial.size {
				RadialSize::Radii([across, down]) => Size {
					width: across.resolve(rect.width),
					height: down.resolve(rect.height),
				},
				RadialSize::Reach { farthest, corner } => {
					reach(Point { x, y }, rect, radial.circle, farthest, corner)
				}
			};
			// 大きさのない円では、すべての点が最後の色になる。
			let (width, height) = (radii.width.max(1e-3), radii.height.max(1e-3));
			let far = (x.max(rect.width - x) / width).hypot(y.max(rect.height - y) / height);
			let stops = gradient.stops_at(width, far.max(1.0));
			// ホストは0から1の位置だけを扱うので、それより外側に色があれば、円の方を広げる。
			let reach = stops.last().map_or(1.0, |stop| stop.0.max(1.0));

			Brush::Radial {
				center: Point {
					x: rect.x + x,
					y: rect.y + y,
				},
				radii: Size {
					width: width * reach,
					height: height * reach,
				},
				stops: (stops.iter())
					.map(|(at, color)| (at / reach, *color))
					.collect(),
			}
		}
		None => linear_brush(gradient, rect),
	}
}

/// 中心から、近いか遠い辺や角までの半径を求める。
fn reach(at: Point, rect: Rect, circle: bool, farthest: bool, corner: bool) -> Size {
	let pick = |a: f32, b: f32| match farthest {
		true => a.abs().max(b.abs()),
		false => a.abs().min(b.abs()),
	};
	let (side_x, side_y) = (
		pick(at.x, rect.width - at.x),
		pick(at.y, rect.height - at.y),
	);
	let (width, height) = match (circle, corner) {
		(true, true) => {
			let radius = side_x.hypot(side_y);

			(radius, radius)
		}
		(true, false) => {
			let radius = match farthest {
				true => side_x.max(side_y),
				false => side_x.min(side_y),
			};

			(radius, radius)
		}
		// 角を通る楕円は、辺に合わせた楕円と同じ縦横比にする。
		(false, true) => (
			side_x * std::f32::consts::SQRT_2,
			side_y * std::f32::consts::SQRT_2,
		),
		(false, false) => (side_x, side_y),
	};

	Size { width, height }
}

/// CSSの角度から、グラデーションの始点と終点を求める。
fn linear_brush(gradient: &Gradient, rect: Rect) -> Brush {
	let (sin, cos) = gradient.line.angle(rect.width, rect.height).sin_cos();
	let half = (rect.width * sin.abs() + rect.height * cos.abs()) / 2.0;
	let center = Point {
		x: rect.x + rect.width / 2.0,
		y: rect.y + rect.height / 2.0,
	};
	let at = |distance: f32| Point {
		x: center.x + sin * distance,
		y: center.y - cos * distance,
	};

	Brush::Linear {
		from: at(-half),
		to: at(half),
		stops: gradient.stops_at(half * 2.0, 1.0),
	}
}
