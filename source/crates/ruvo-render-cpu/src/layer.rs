//! スクロール中の画面を、先に描いた画素を重ねて作る。
//!
//! 下の画面と中身を一度だけ描き、毎回の描画では行を写すだけにする。

use std::rc::Rc;

use ruvo_platform::{Color, Rect, Scene, ScrollLayer};

use crate::bounds::Area;
use crate::damage::Survey;
use crate::{CpuRenderer, PIXEL, byte_count};

/// 描いておいた画素。
#[derive(Default)]
pub(crate) struct Cache {
	base: u64,
	key: u64,
	screen: Vec<u8>,
	content: Vec<u8>,
	content_size: (u16, u16),
}

impl CpuRenderer {
	/// 次の [`Self::draw`] か [`Self::draw_into`] を、`layer` を使って描く。`None` なら、
	/// 描いておいた画素を手放す。
	pub fn set_scroll_layer(&mut self, layer: Option<Rc<ScrollLayer>>) {
		if layer.is_none() {
			self.layers = None;
		}

		self.pending = layer;
	}

	/// 下の画面に、ずらした中身とスクロールバーを重ねる。`pixels` は `size` の画面全体。
	pub(crate) fn compose(
		&mut self,
		scene: &Scene,
		layer: &ScrollLayer,
		size: (u16, u16),
		pixels: &mut [u8],
	) {
		let content_size = Self::dimensions(&layer.content);
		let mut cache = self.layers.take().unwrap_or_default();
		let full = full_offset(layer, scene.scale, size, content_size);

		if full.is_some() {
			// 全面を覆うときは下地を描かず、前の下地の領域も手放す。
			cache.screen = Vec::new();
		} else if cache.base != layer.base || cache.screen.len() != pixels.len() {
			if cache.screen.len() != pixels.len() {
				cache.screen = vec![0; pixels.len()];
			}

			self.render_whole(scene, size, &mut cache.screen);
			cache.base = layer.base;
		}

		if cache.key != layer.key || cache.content_size != content_size {
			if cache.content_size != content_size {
				cache.content = vec![0; byte_count(content_size)];
			}

			self.render_whole(&layer.content, content_size, &mut cache.content);
			cache.key = layer.key;
			cache.content_size = content_size;
		}

		if let Some(start) = full {
			pixels.copy_from_slice(&cache.content[start..start + pixels.len()]);
		} else {
			pixels.copy_from_slice(&cache.screen);
			copy_rows(layer, scene.scale, &cache, size, pixels);
		}

		for (rect, color) in &layer.bars {
			blend(pixels, size, scene.scale, *rect, *color);
		}

		self.layers = Some(cache);
		// 前の画面と比べる描き直しは、次の全体の描画からやり直す。
		self.shown = None;
		self.replaced.clear();
		self.redrawn = vec![Area::whole(size)];
	}

	/// 画面全体を描く。
	fn render_whole(&mut self, scene: &Scene, size: (u16, u16), pixels: &mut [u8]) {
		let survey = Survey::new(scene, size, &mut self.fonts, false);

		self.fit_images(scene, &survey.areas);
		self.render(scene, &survey, &[Area::whole(size)], size, pixels);
	}
}

/// 中身から画面全体を続けて写せる場合、最初のバイトの位置を返す。
fn full_offset(
	layer: &ScrollLayer,
	scale: f32,
	size: (u16, u16),
	content: (u16, u16),
) -> Option<usize> {
	let pixel = |value: f32| (value * scale).round() as u32;
	let shift = pixel(layer.shift);
	let fits = pixel(layer.rect.x) == 0
		&& pixel(layer.rect.y) == 0
		&& pixel(layer.rect.height) >= u32::from(size.1)
		&& content.0 == size.0
		&& shift <= u32::from(content.1)
		&& shift + u32::from(size.1) <= u32::from(content.1);

	fits.then(|| shift as usize * usize::from(size.0) * PIXEL)
}

/// 中身の、枠に見える行を画面に写す。
fn copy_rows(layer: &ScrollLayer, scale: f32, cache: &Cache, size: (u16, u16), pixels: &mut [u8]) {
	let physical = |length: f32| (length * scale).round().max(0.0) as usize;
	let (width, height) = (usize::from(size.0), usize::from(size.1));
	let content_width = usize::from(cache.content_size.0);
	let content_height = usize::from(cache.content_size.1);
	let (left, top) = (physical(layer.rect.x), physical(layer.rect.y));
	let shift = physical(layer.shift);
	let columns = content_width.min(width.saturating_sub(left));
	let rows = physical(layer.rect.height)
		.min(height.saturating_sub(top))
		.min(content_height.saturating_sub(shift));

	for row in 0..rows {
		let from = (shift + row) * content_width * PIXEL;
		let to = ((top + row) * width + left) * PIXEL;

		pixels[to..to + columns * PIXEL]
			.copy_from_slice(&cache.content[from..from + columns * PIXEL]);
	}
}

/// 不透明な画面の四角形に、半透明の色を重ねる。
fn blend(pixels: &mut [u8], size: (u16, u16), scale: f32, rect: Rect, color: Color) {
	let (width, height) = (usize::from(size.0), usize::from(size.1));
	let physical =
		|length: f32, limit: usize| ((length * scale).round().max(0.0) as usize).min(limit);
	let (left, right) = (physical(rect.x, width), physical(rect.right(), width));
	let (top, bottom) = (physical(rect.y, height), physical(rect.bottom(), height));
	let alpha = color.a.clamp(0.0, 1.0);
	let source = [color.r, color.g, color.b];

	for y in top..bottom {
		for x in left..right {
			let at = (y * width + x) * PIXEL;

			for (channel, value) in source.iter().enumerate() {
				let below = f32::from(pixels[at + channel]);

				pixels[at + channel] =
					(value * 255.0 * alpha + below * (1.0 - alpha)).round() as u8;
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use ruvo_platform::Size;

	use super::*;

	/// 白い下地の上に黒い中身を置く。ホストが所有する表示用領域も毎回使う。
	fn render(renderer: &mut CpuRenderer, top: f32) -> Vec<u8> {
		let screen = Scene {
			size: Size {
				width: 16.0,
				height: 16.0,
			},
			scale: 1.0,
			background: Color::WHITE,
			commands: Vec::new(),
		};
		let mut pixels = vec![0; 16 * 16 * PIXEL];

		renderer.set_scroll_layer(Some(Rc::new(ScrollLayer {
			base: 1,
			key: 2,
			rect: Rect::new(0.0, top, 16.0, 16.0 - top),
			shift: 4.0,
			content: Rc::new(Scene {
				size: Size {
					width: 16.0,
					height: 24.0,
				},
				background: Color::BLACK,
				..screen.clone()
			}),
			bars: Vec::new(),
		})));
		assert!(renderer.draw_into(&screen, &mut pixels));
		pixels
	}

	/// 下地が必要な場合だけ保存し、面の切り替え、終了、メモリ警告ですべて手放す。
	#[test]
	fn holds_pixels_only_for_visible_layers() {
		let mut renderer = CpuRenderer::new();

		for top in [2.0, 0.0, 2.0, 0.0] {
			let pixels = render(&mut renderer, top);
			let cache = renderer.layers.as_ref().unwrap();

			assert_eq!(cache.screen.capacity() == 0, top == 0.0);
			assert_eq!(cache.content.len(), 16 * 24 * PIXEL);

			for (index, pixel) in pixels.as_chunks::<PIXEL>().0.iter().enumerate() {
				let expected = if index / 16 < top as usize {
					[255; 4]
				} else {
					[0, 0, 0, 255]
				};

				assert_eq!(*pixel, expected);
			}
		}

		renderer.set_scroll_layer(None);
		assert!(renderer.layers.is_none());
		render(&mut renderer, 0.0);
		renderer.trim();
		assert!(renderer.layers.is_none());
	}
}
