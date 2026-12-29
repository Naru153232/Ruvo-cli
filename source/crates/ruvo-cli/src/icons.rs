//! 設定の PNG 1 枚から、Windows、Linux、Web の配布版のアイコンを作る。
//!
//! Apple の OS と Android は、それぞれの道具と仕組みで作る。

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result, ensure};

/// Windows の実行ファイルに入れる大きさ。
const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
/// 読み込むアイコンの一辺の上限。展開後のメモリーを抑える。
const MAX_SIDE: u32 = 4096;

/// 正方形の RGBA の画像。
pub struct Image {
	pub side: u32,
	pub pixels: Vec<u8>,
}

impl Image {
	/// PNG を読み、8 ビットの RGBA にそろえる。
	pub fn read(path: &Path) -> Result<Self> {
		let file = BufReader::new(File::open(path)?);
		let mut decoder = png::Decoder::new(file);

		decoder.set_transformations(png::Transformations::normalize_to_color8());
		let mut reader = decoder.read_info()?;
		let (width, height) = (reader.info().width, reader.info().height);

		ensure!(
			width == height && width <= MAX_SIDE,
			"icon must be a square PNG up to {MAX_SIDE} pixels on a side"
		);
		let size = reader.output_buffer_size().context("icon is too large")?;
		let mut data = vec![0; size];
		let info = reader.next_frame(&mut data)?;

		data.truncate(info.buffer_size());
		let pixels = match info.color_type {
			png::ColorType::Rgba => data,
			png::ColorType::Rgb => data
				.as_chunks::<3>()
				.0
				.iter()
				.flat_map(|p| [p[0], p[1], p[2], 255])
				.collect(),
			png::ColorType::GrayscaleAlpha => data
				.as_chunks::<2>()
				.0
				.iter()
				.flat_map(|p| [p[0], p[0], p[0], p[1]])
				.collect(),
			png::ColorType::Grayscale => data.iter().flat_map(|&v| [v, v, v, 255]).collect(),
			png::ColorType::Indexed => anyhow::bail!("Cannot read the icon colors"),
		};

		Ok(Self {
			side: width,
			pixels,
		})
	}

	/// 重なる範囲の平均で大きさを変える。透明な画素の色は混ぜない。
	pub fn resized(&self, side: u32) -> Self {
		let (from, to) = (u64::from(self.side), u64::from(side));
		let mut pixels = Vec::with_capacity((to * to * 4) as usize);
		// 元と先の両方を割り切れる座標で数える。元の 1 画素の幅は to、先は from になる。
		let overlap = |index: u64, target: u64| {
			((index + 1) * to).min((target + 1) * from) - (index * to).max(target * from)
		};

		for y in 0..to {
			for x in 0..to {
				let mut sum = [0_u64; 3];
				let mut alpha = 0;

				for source_y in y * from / to..((y + 1) * from).div_ceil(to) {
					for source_x in x * from / to..((x + 1) * from).div_ceil(to) {
						let at = ((source_y * from + source_x) * 4) as usize;
						let pixel = &self.pixels[at..at + 4];
						let weight =
							overlap(source_x, x) * overlap(source_y, y) * u64::from(pixel[3]);

						alpha += weight;

						for (total, &value) in sum.iter_mut().zip(pixel) {
							*total += u64::from(value) * weight;
						}
					}
				}

				for total in sum {
					pixels.push(((total + alpha / 2).checked_div(alpha).unwrap_or(0)) as u8);
				}

				pixels.push(((alpha + from * from / 2) / (from * from)) as u8);
			}
		}

		Self { side, pixels }
	}

	/// PNG にする。
	pub fn png(&self) -> Result<Vec<u8>> {
		let mut data = Vec::new();
		let mut encoder = png::Encoder::new(&mut data, self.side, self.side);

		encoder.set_color(png::ColorType::Rgba);
		encoder.set_depth(png::BitDepth::Eight);
		let mut writer = encoder.write_header()?;

		writer.write_image_data(&self.pixels)?;
		writer.finish()?;
		Ok(data)
	}

	/// アイコンのリソースの中身にする。256 画素は PNG、それより小さいものは古い形式の DIB。
	fn icon_data(&self) -> Result<Vec<u8>> {
		if self.side >= 256 {
			return self.png();
		}

		let side = self.side as usize;
		// 透明の型抜きは使わないが、形式として必要になる。行は 4 バイトの倍数にする。
		let mask = side.div_ceil(32) * 4 * side;
		let mut data = Vec::new();

		data.extend(40_u32.to_le_bytes());
		data.extend(self.side.to_le_bytes());
		data.extend((self.side * 2).to_le_bytes());
		data.extend(1_u16.to_le_bytes());
		data.extend(32_u16.to_le_bytes());
		data.extend([0; 24]);

		for row in self.pixels.chunks_exact(side * 4).rev() {
			data.extend(
				row.as_chunks::<4>()
					.0
					.iter()
					.flat_map(|p| [p[2], p[1], p[0], p[3]]),
			);
		}

		data.resize(data.len() + mask, 0);
		Ok(data)
	}
}

/// 実行ファイルに書くアイコン。番号の順の画像と、それをまとめる表。
#[cfg_attr(not(windows), allow(dead_code))]
pub struct WindowsIcon {
	pub images: Vec<Vec<u8>>,
	pub group: Vec<u8>,
}

impl WindowsIcon {
	/// 各大きさの画像と、GRPICONDIR の形の表を作る。画像の番号は 1 から。
	pub fn new(source: &Image) -> Result<Self> {
		let mut images = Vec::new();
		let mut group = vec![0, 0, 1, 0];

		group.extend((ICO_SIZES.len() as u16).to_le_bytes());

		for (id, side) in (1_u16..).zip(ICO_SIZES) {
			let data = source.resized(side).icon_data()?;
			// 256 は 0 と書く決まりになっている。
			let byte = u8::try_from(side).unwrap_or(0);

			group.extend([byte, byte, 0, 0, 1, 0, 32, 0]);
			group.extend(u32::try_from(data.len())?.to_le_bytes());
			group.extend(id.to_le_bytes());
			images.push(data);
		}

		Ok(Self { images, group })
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 縮小は透明な画素の色を混ぜず、表は大きさの数だけ項目を持つ。
	#[test]
	fn resizes_and_groups() {
		let source = Image {
			side: 2,
			pixels: [
				[255, 0, 0, 255],
				[0, 255, 0, 0],
				[255, 0, 0, 255],
				[0, 255, 0, 0],
			]
			.concat(),
		};

		assert_eq!(source.resized(1).pixels, [255, 0, 0, 128]);
		assert_eq!(source.resized(4).pixels.len(), 64);
		let icon = WindowsIcon::new(&source).unwrap();

		assert_eq!(icon.images.len(), ICO_SIZES.len());
		assert_eq!(icon.group.len(), 6 + 14 * ICO_SIZES.len());
		assert_eq!(icon.images[0].len(), 40 + 16 * 16 * 4 + 4 * 16);
	}
}
