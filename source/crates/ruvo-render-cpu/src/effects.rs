//! 効果をかける面ごとに命令を順に処理し、背景はそこまでに描いた範囲から読む。

mod backdrop;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use ruvo_platform::{Color, Command, Filter, Projection, Rect};
use vello_cpu::kurbo::Affine;
use vello_cpu::peniko::{ImageAlphaType, ImageSampler};
use vello_cpu::{Image, ImageSource, PixelMetadata, Pixmap};

use crate::bounds::cover;
use crate::shapes::{affine, clip_path, rect, vector_path};
use crate::workspace::{Workspace, closing};
use crate::{Area, CpuRenderer, PIXEL, Places, filters, project};
use backdrop::Background;

/// 1回計算した効果と位置。半透明の面の途中で背景を読むときも、同じ画素を使う。
struct Layer {
	region: Area,
	pixels: Arc<Pixmap>,
}

impl Layer {
	/// 乗算済みの RGBA8 を描画器で共有できる形にする。
	fn new(region: Area, pixels: Vec<u8>) -> Self {
		let metadata = PixelMetadata {
			may_have_transparency: true,
			alpha_type: ImageAlphaType::AlphaPremultiplied,
		};
		let pixmap = Pixmap::from_parts(pixels, region.width(), region.height(), metadata);

		Self {
			region,
			pixels: Arc::new(pixmap),
		}
	}
}

impl CpuRenderer {
	/// 命令を順に描く。効果は先に画素にして、その結果だけを背景にも使う。
	pub(super) fn run(
		&mut self,
		commands: &[Command],
		places: Option<Places>,
		limit: Area,
		background: Color,
		base: Affine,
	) {
		let mut behind = Background::new(commands, base, limit, background);
		let mut transforms = vec![base];
		let mut index = 0;

		self.context.set_transform(base);

		while index < commands.len() {
			let command = &commands[index];

			if places.is_some_and(|p| !p.areas[index].touches(&p.drawn)) {
				index += 1;
				continue;
			}

			let transform = transforms.last().copied().unwrap_or_default();
			let layer = match command {
				Command::PushFilter(_) | Command::PushProjection { .. } | Command::PushMask(_) => {
					let end = closing(commands, index);
					let region = places.map_or(limit, |p| p.areas[index].intersect(&limit));
					let inner = &commands[index + 1..end];

					index = end;
					self.group(command, inner, region, transform)
				}
				Command::Backdrop { shape, filters, .. } => {
					// 全体の描画で調べた範囲には、祖先による切り抜きも反映されている。
					let shown = match places {
						Some(places) => places.areas[index].intersect(&limit),
						None => cover(rect(shape.rect), transform, 1.0, limit),
					};

					self.backdrop(&behind, shown, filters, transform)
				}
				_ => None,
			};

			self.draw_step(command, layer.as_ref(), &mut transforms);
			behind.remember(command, layer);
			index += 1;
		}
	}

	/// 普通の命令はそのまま描き、画素にした命令は元の位置に重ねる。
	fn draw_step(
		&mut self,
		command: &Command,
		layer: Option<&Layer>,
		transforms: &mut Vec<Affine>,
	) {
		if let Some(layer) = layer {
			self.paste(
				layer,
				command,
				transforms.last().copied().unwrap_or_default(),
			);
		} else {
			self.command(command, transforms);
		}
	}

	/// まとまりの種類に応じて、別の面で描いた画素を加工する。
	fn group(
		&mut self,
		command: &Command,
		commands: &[Command],
		limit: Area,
		transform: Affine,
	) -> Option<Layer> {
		match command {
			Command::PushFilter(filters) => self.filtered(commands, filters, limit, transform),
			Command::PushProjection { area, matrix } => {
				self.projected(commands, *area, matrix, limit, transform)
			}
			Command::PushMask(mask) => self.masked(commands, mask, limit, transform),
			_ => None,
		}
	}

	/// 透明な作業領域に中身を描き、効果を順にかけてから見える部分だけを残す。
	fn filtered(
		&mut self,
		commands: &[Command],
		filters: &[Filter],
		limit: Area,
		transform: Affine,
	) -> Option<Layer> {
		let space = Workspace::new(commands, filters, transform, limit, &mut self.fonts)?;
		let region = space.source;
		let mut pixels = self.offscreen(space.size, region, Color::TRANSPARENT, |renderer| {
			renderer.run(commands, None, region, Color::TRANSPARENT, space.transform);
		});

		for filter in filters {
			filters::apply(
				&mut pixels,
				region.width(),
				region.height(),
				filter,
				transform,
			);
		}

		Some(Layer::new(space.shown, space.cut(pixels)))
	}

	/// 中身とマスクを別々に描き、中身の画素にマスクの不透明度を掛ける。
	fn masked(
		&mut self,
		commands: &[Command],
		mask: &[Command],
		limit: Area,
		transform: Affine,
	) -> Option<Layer> {
		let space = Workspace::new(commands, &[], transform, limit, &mut self.fonts)?;
		let region = space.source;
		let mut draw = |commands: &[Command]| {
			self.offscreen(space.size, region, Color::TRANSPARENT, |renderer| {
				renderer.run(commands, None, region, Color::TRANSPARENT, space.transform);
			})
		};
		let mut pixels = draw(commands);
		let cover = draw(mask);

		for (pixel, cover) in pixels
			.as_chunks_mut::<PIXEL>()
			.0
			.iter_mut()
			.zip(cover.as_chunks::<PIXEL>().0)
		{
			let amount = u16::from(cover[3]);

			for channel in pixel {
				*channel = ((u16::from(*channel) * amount + 127) / 255) as u8;
			}
		}

		Some(Layer::new(space.shown, space.cut(pixels)))
	}

	/// 平らな作業領域に中身を描き、奥行きのある平面に写す。
	fn projected(
		&mut self,
		commands: &[Command],
		area: Rect,
		matrix: &Projection,
		limit: Area,
		transform: Affine,
	) -> Option<Layer> {
		let matrix = project::placed(transform, matrix);
		let shown = project::touched(&matrix, area, limit);

		if shown.is_empty() {
			return None;
		}

		let sheet = matrix.sheet(area, project::screen_of(shown))?;
		let [width, height] = sheet.size.map(|length| length as u16);
		let whole = Area::whole((width, height));
		let place = affine(&sheet.place);
		let pixels = self.offscreen((width, height), whole, Color::TRANSPARENT, |renderer| {
			renderer.run(commands, None, whole, Color::TRANSPARENT, place);
		});

		Some(Layer::new(shown, project::project(&pixels, &sheet, shown)))
	}

	/// 新しい作業領域で描き、必要な部分だけ画素にする。元の面と字形のキャッシュは混ぜない。
	fn offscreen(
		&mut self,
		size: (u16, u16),
		region: Area,
		background: Color,
		draw: impl FnOnce(&mut Self),
	) -> Vec<u8> {
		let context = std::mem::replace(&mut self.context, crate::single_context(size));
		let resources = std::mem::take(&mut self.resources);

		draw(self);

		let pixels = self.read_region(region, background);

		self.context = context;
		self.resources = resources;
		pixels
	}

	/// 今の面の `region` の範囲だけを画素にする。変形や切り抜きはそのまま続けて使える。
	fn read_region(&mut self, region: Area, background: Color) -> Vec<u8> {
		let mut pixels = vec![0; region.pixels() * PIXEL];

		self.context.flush();
		self.rasterize(background, region, &mut pixels);
		pixels
	}

	/// 画素の位置に合わせて重ねる。背景への効果は、指定された形と輪郭の内側だけに限る。
	fn paste(&mut self, layer: &Layer, command: &Command, transform: Affine) {
		let region = layer.region;
		let (left, top) = (f64::from(region.left), f64::from(region.top));
		let place = vello_cpu::kurbo::Rect::new(
			left,
			top,
			f64::from(region.right),
			f64::from(region.bottom),
		);
		let context = &mut self.context;

		context.set_transform(Affine::IDENTITY);
		context.set_paint(Image {
			image: ImageSource::Pixmap(layer.pixels.clone()),
			sampler: ImageSampler::default(),
		});
		context.set_paint_transform(Affine::translate((left, top)));

		if let Command::Backdrop { shape, outline, .. } = command {
			if let Some(path) = outline {
				context.push_clip_path(&(transform * vector_path(path)));
			}

			let path = clip_path(shape, transform, (context.width(), context.height()));

			context.push_clip_path(&(transform * path));
			context.fill_rect(&place);
			context.pop_clip();

			if outline.is_some() {
				context.pop_clip();
			}
		} else {
			context.fill_rect(&place);
		}

		context.reset_paint_transform();
		context.set_transform(transform);
	}
}
