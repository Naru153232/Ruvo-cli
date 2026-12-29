//! 動画の画面を、描いた画素の上の要素の位置に重ねる。
//!
//! X11 では動画の部品に子ウィンドウを渡せるが、Wayland では別の面を渡す仕組みが winit にない。画面は
//! もともと CPU で描いて共有メモリで見せるので、どちらでも同じになるよう、表示する直前に画素を写す。

use ruvo_desktop::fit_video;
use ruvo_platform::{Overlay, OverlayContent, Rect};

use super::video::{Item, Players};
use super::video_pipeline::Picture;

/// 補間の重みの細かさ。
const WEIGHT: u32 = 256;

/// 重ねる先の画素と大きさ。
pub struct Canvas<'a> {
	pub width: usize,
	pub height: usize,
	/// 論理ピクセル1つあたりの物理ピクセル数。
	pub scale: f32,
	pub pixels: &'a mut [u8],
}

/// 元の画素の番号、次の画素の番号、次の画素の重み。
type Sample = (usize, usize, u32);

/// 論理ピクセルの長さを画素にする。
fn pixel(value: f32, scale: f32) -> i32 {
	(value * scale).round() as i32
}

/// 長さ `target` に引き伸ばした `source` 個の画素のうち、`range` の位置の読み方を決める。
fn samples(source: u32, target: i32, range: std::ops::Range<i32>) -> Vec<Sample> {
	let ratio = f64::from(source) / f64::from(target);
	let last = f64::from(source - 1);

	range
		.map(|at| {
			let position = ((f64::from(at) + 0.5) * ratio - 0.5).clamp(0.0, last);
			let first = position as usize;
			let weight = ((position - first as f64) * f64::from(WEIGHT)) as u32;

			(first, (first + 1).min(last as usize), weight)
		})
		.collect()
}

/// `picture` を `video` の四角形に引き伸ばし、`clip` の中だけに写す。
fn blit(canvas: &mut Canvas<'_>, picture: &Picture, video: Rect, clip: [Rect; 2]) {
	let scale = canvas.scale;
	let (left, top) = (pixel(video.x, scale), pixel(video.y, scale));
	let width = pixel(video.x + video.width, scale) - left;
	let height = pixel(video.y + video.height, scale) - top;
	let (mut x, mut y) = (
		left.max(0)..(left + width).min(canvas.width as i32),
		top.max(0)..(top + height).min(canvas.height as i32),
	);

	for area in clip {
		x.start = x.start.max(pixel(area.x, scale));
		x.end = x.end.min(pixel(area.x + area.width, scale));
		y.start = y.start.max(pixel(area.y, scale));
		y.end = y.end.min(pixel(area.y + area.height, scale));
	}

	if x.is_empty() || y.is_empty() || picture.width == 0 || picture.height == 0 {
		return;
	}

	let columns = samples(picture.width, width, x.start - left..x.end - left);
	let rows = samples(picture.height, height, y.start - top..y.end - top);
	let stride = picture.width as usize * 4;

	for (line, (upper, lower, down)) in (y.start as usize..).zip(rows) {
		let start = (line * canvas.width + x.start as usize) * 4;
		let target = &mut canvas.pixels[start..start + columns.len() * 4];
		let upper = &picture.pixels[upper * stride..][..stride];
		let lower = &picture.pixels[lower * stride..][..stride];

		for (target, (first, next, across)) in
			target.as_chunks_mut::<4>().0.iter_mut().zip(&columns)
		{
			let (first, next) = (first * 4, next * 4);

			for channel in 0..3 {
				let mix = |line: &[u8]| {
					u32::from(line[first + channel]) * (WEIGHT - across)
						+ u32::from(line[next + channel]) * across
				};

				target[channel] =
					((mix(upper) * (WEIGHT - down) + mix(lower) * down) / (WEIGHT * WEIGHT)) as u8;
			}

			target[3] = 255;
		}
	}
}

/// 見せる要素と合わせ方があれば、重ねる順番と置く場所を返す。
fn placement(item: &Item) -> Option<(usize, &Overlay, Rect)> {
	let (order, overlay) = item.overlay.as_ref()?;
	let OverlayContent::Video { fit, .. } = &overlay.content else {
		return None;
	};
	let size = (item.picture.width, item.picture.height);
	let video = fit_video(overlay.frame, size, *fit)?;

	overlay.visible.then_some((*order, overlay, video))
}

impl Players {
	/// 重ねる動画の一覧を、順番と一緒に覚える。一覧にないものは見せない。
	pub fn set_overlays(&self, overlays: &[Overlay]) {
		for (id, item) in self.items.borrow_mut().iter_mut() {
			item.overlay = overlays
				.iter()
				.position(
					|overlay| matches!(&overlay.content, OverlayContent::Video { media, .. } if media == id),
				)
				.map(|order| (order, overlays[order].clone()));
		}
	}

	/// 見せる画面があるかを返す。
	pub fn has_pictures(&self) -> bool {
		self.items
			.borrow()
			.values()
			.any(|item| placement(item).is_some())
	}

	/// 見せる動画を一覧の順番に重ねる。後の要素ほど手前になる。
	pub fn compose(&self, mut canvas: Canvas<'_>) {
		let items = self.items.borrow();
		let mut shown: Vec<_> = items
			.values()
			.filter_map(|item| Some((placement(item)?, &item.picture)))
			.collect();

		shown.sort_by_key(|((order, ..), _)| *order);

		for ((_, overlay, video), picture) in shown {
			blit(&mut canvas, picture, video, [overlay.frame, overlay.clip]);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 左半分が赤、右半分が青の、横 4 縦 2 の画面を作る。
	fn picture() -> Picture {
		let row = [
			[255, 0, 0, 0],
			[255, 0, 0, 0],
			[0, 0, 255, 0],
			[0, 0, 255, 0],
		]
		.concat();

		Picture {
			width: 4,
			height: 2,
			pixels: [row.clone(), row].concat(),
		}
	}

	/// 横 8 縦 8 の白い面に重ね、指定の位置の色を返す。
	fn draw(video: Rect, clip: Rect, at: &[(usize, usize)]) -> Vec<[u8; 4]> {
		let mut pixels = vec![255; 8 * 8 * 4];

		blit(
			&mut Canvas {
				width: 8,
				height: 8,
				scale: 1.0,
				pixels: &mut pixels,
			},
			&picture(),
			video,
			[video, clip],
		);
		at.iter()
			.map(|(x, y)| pixels[(y * 8 + x) * 4..][..4].try_into().unwrap())
			.collect()
	}

	/// 2 倍に引き伸ばし、周りの画素を変えない。
	#[test]
	fn stretches_picture_and_keeps_surroundings() {
		let video = Rect::new(0.0, 2.0, 8.0, 4.0);

		assert_eq!(
			draw(video, video, &[(0, 2), (7, 5), (0, 1), (0, 6)]),
			[[255, 0, 0, 255], [0, 0, 255, 255], [255; 4], [255; 4]]
		);
	}

	/// 面と切り抜きの外には書かない。
	#[test]
	fn clips_picture_outside_canvas() {
		let video = Rect::new(-4.0, -2.0, 16.0, 12.0);
		let clip = Rect::new(1.0, 1.0, 2.0, 2.0);

		assert_eq!(
			draw(video, clip, &[(1, 1), (1, 2), (0, 0), (3, 3), (7, 7)]),
			[
				[255, 0, 0, 255],
				[255, 0, 0, 255],
				[255; 4],
				[255; 4],
				[255; 4]
			]
		);
	}
}
