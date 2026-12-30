//! 描画命令が触れる範囲を、物理ピクセルで見積もる。
//!
//! 見積もりは実際より広くてよいが、狭いと、前の画素が残ったり、必要な命令を省いたりする。

use std::collections::HashMap;

use ruvo_platform::{Command, FontData, GlyphRun};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};
use vello_cpu::kurbo::{Affine, Rect};

use crate::shapes::{rect, shadow_reach, stroke_reach, vector_extent};

/// アンチエイリアスで端の外側へはみ出す幅。
const EDGE: f64 = 1.0;
/// 文字の基線を物理ピクセルに合わせるときに、さらにずれる幅。
const SNAP: f64 = 1.0;
/// 字形の範囲に足す余白(em)。合成太字と、可変フォントや絵文字のはみ出しを含める。
const GLYPH_MARGIN: f64 = 0.25;

/// 描画面の一部。右端と下端は含まない。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Area {
	pub left: u16,
	pub top: u16,
	pub right: u16,
	pub bottom: u16,
}

impl Area {
	/// 描画面の全体を返す。
	pub fn whole((right, bottom): (u16, u16)) -> Self {
		Self {
			left: 0,
			top: 0,
			right,
			bottom,
		}
	}

	/// 画素の数を返す。
	pub fn pixels(&self) -> usize {
		usize::from(self.width()) * usize::from(self.height())
	}

	/// 幅を返す。
	pub fn width(&self) -> u16 {
		self.right.saturating_sub(self.left)
	}

	/// 高さを返す。
	pub fn height(&self) -> u16 {
		self.bottom.saturating_sub(self.top)
	}

	/// 画素を1つも含まないかを返す。
	pub fn is_empty(&self) -> bool {
		self.width() == 0 || self.height() == 0
	}

	/// 重なる部分を返す。
	pub(crate) fn intersect(&self, other: &Self) -> Self {
		Self {
			left: self.left.max(other.left),
			top: self.top.max(other.top),
			right: self.right.min(other.right),
			bottom: self.bottom.min(other.bottom),
		}
	}

	/// 両方を含む最小の範囲を返す。空の範囲は数えない。
	pub(crate) fn union(&self, other: &Self) -> Self {
		if self.is_empty() {
			return *other;
		}

		if other.is_empty() {
			return *self;
		}

		Self {
			left: self.left.min(other.left),
			top: self.top.min(other.top),
			right: self.right.max(other.right),
			bottom: self.bottom.max(other.bottom),
		}
	}

	/// 四方へ `by` 画素ずつ広げる。
	pub(crate) fn widen(&self, by: u16) -> Self {
		Self {
			left: self.left.saturating_sub(by),
			top: self.top.saturating_sub(by),
			right: self.right.saturating_add(by),
			bottom: self.bottom.saturating_add(by),
		}
	}

	/// `across` と `down` だけずらす。はみ出す部分は切り取る。
	pub(crate) fn shifted(&self, across: i32, down: i32) -> Self {
		let moved = |at: u16, by: i32| (i32::from(at) + by).clamp(0, u16::MAX.into()) as u16;

		Self {
			left: moved(self.left, across),
			top: moved(self.top, down),
			right: moved(self.right, across),
			bottom: moved(self.bottom, down),
		}
	}

	/// 画素を共有するかを返す。
	pub(crate) fn touches(&self, other: &Self) -> bool {
		!self.intersect(other).is_empty()
	}
}

/// 変形した四角形が触れる画素を返す。計算できない値なら `limit` 全体とみなす。
pub fn cover(shape: Rect, transform: Affine, padding: f64, limit: Area) -> Area {
	let moved = transform
		.transform_rect_bbox(shape.abs())
		.inflate(padding, padding);

	if !moved.is_finite() {
		return limit;
	}

	// u16の範囲外の値は、変換するときに端の値になる。
	Area {
		left: moved.x0.floor() as u16,
		top: moved.y0.floor() as u16,
		right: moved.x1.ceil() as u16,
		bottom: moved.y1.ceil() as u16,
	}
	.intersect(&limit)
}

/// フォントごとに、すべての字形が収まる範囲を覚える。単位はemで、y軸は上向き。
#[derive(Default)]
pub struct Fonts(HashMap<(u64, u32), Rect>);

impl Fonts {
	/// 命令が触れる画素を返す。何も描かない命令では空になる。
	pub fn area(&mut self, command: &Command, transform: Affine, limit: Area) -> Area {
		let shape = match command {
			Command::Fill { shape, .. } => rect(shape.rect),
			Command::Ring { outer, .. } => rect(outer.rect),
			Command::Quad { points, .. } => {
				let corner =
					|index: usize| (f64::from(points[index].x), f64::from(points[index].y));

				Rect::from_points(corner(0), corner(1))
					.union(Rect::from_points(corner(2), corner(3)))
			}
			Command::Path { path, .. } => match vector_extent(path) {
				Some(shape) => shape,
				None => return Area::default(),
			},
			Command::Stroke { path, stroke, .. } => match vector_extent(path) {
				Some(shape) => {
					let reach = stroke_reach(stroke);

					shape.inflate(reach, reach)
				}
				None => return Area::default(),
			},
			Command::Shadow { shape, blur, .. } => {
				let reach = shadow_reach(blur / 2.0);

				rect(shape.rect).abs().inflate(reach, reach)
			}
			Command::Image {
				rect: target, clip, ..
			} => rect(target.intersect(&clip.rect)),
			Command::Backdrop { shape, .. } => rect(shape.rect),
			Command::Glyphs(run) => {
				return match self.glyphs(run) {
					Some(shape) => cover(shape, transform, EDGE + SNAP, limit),
					None => Area::default(),
				};
			}
			Command::Text(_)
			| Command::PushClip(_)
			| Command::PushClipPath { .. }
			| Command::PopClip
			| Command::PushOpacity(_)
			| Command::PopOpacity
			| Command::PushFilter(_)
			| Command::PopFilter
			| Command::PushMask(_)
			| Command::PopMask
			| Command::PushTransform(_)
			| Command::PopTransform
			| Command::PushProjection { .. }
			| Command::PopProjection => return Area::default(),
		};

		cover(shape, transform, EDGE, limit)
	}

	/// 字形の並びが収まる範囲を返す。字形がなければ `None`。
	fn glyphs(&mut self, run: &GlyphRun) -> Option<Rect> {
		let mut places = run.glyphs.iter().map(|glyph| {
			let (x, y) = (f64::from(glyph.x), f64::from(glyph.y));

			Rect::new(x, y, x, y)
		});
		let first = places.next()?;
		let origins = places.fold(first, |all, place| all.union(place));

		let size = f64::from(run.font_size);
		let shape = self.extent(&run.font);
		// 傾けた字形は、基線から遠いほど横へずれる。
		let slope = f64::from(run.skew).to_radians().tan().abs();
		let lean = slope * shape.y0.abs().max(shape.y1.abs());

		Some(Rect::new(
			origins.x0 + (shape.x0 - lean) * size,
			origins.y0 - shape.y1 * size,
			origins.x1 + (shape.x1 + lean) * size,
			origins.y1 - shape.y0 * size,
		))
	}

	/// フォントの字形が収まる範囲を返す。
	fn extent(&mut self, font: &FontData) -> Rect {
		*self
			.0
			.entry((font.id, font.index))
			.or_insert_with(|| read_extent(font))
	}
}

/// 字形全体の範囲をフォントから読む。ビットマップの字形は記録に含まれないので、1文字分の枠も足す。
fn read_extent(font: &FontData) -> Rect {
	let usual = Rect::new(-0.25, -0.5, 1.25, 1.25);
	let bounds = FontRef::from_index((*font.bytes).as_ref(), font.index)
		.ok()
		.and_then(|font| font.metrics(Size::new(1.0), LocationRef::default()).bounds);
	let shape = bounds.map_or(usual, |bounds| {
		usual.union(Rect::new(
			bounds.x_min.into(),
			bounds.y_min.into(),
			bounds.x_max.into(),
			bounds.y_max.into(),
		))
	});

	shape.inflate(GLYPH_MARGIN, GLYPH_MARGIN)
}
