//! PNG の読み書きと JPEG の読み込み。

use ruvo_platform::msg;
use std::fs::File;
use std::io::{BufRead, BufWriter, Seek};
use std::path::Path;

use ruvo_platform::Size;

/// アルファを乗算済みのRGBA8の画像。
pub struct Pixels {
	pub width: u16,
	pub height: u16,
	pub data: Vec<u8>,
}

impl Pixels {
	/// 画像の大きさを返す。
	pub fn size(&self) -> Size {
		Size {
			width: self.width.into(),
			height: self.height.into(),
		}
	}
}

impl From<Pixels> for ruvo_render_cpu::DecodedImage {
	/// 縮めずに読むので、配置にも画素の大きさを使う。
	fn from(pixels: Pixels) -> Self {
		Self {
			natural: pixels.size(),
			width: pixels.width,
			height: pixels.height,
			pixels: pixels.data,
		}
	}
}

/// 大きな画像を展開する前に画素数を制限する。
const MAX_PIXELS: u64 = 16 * 1024 * 1024;

/// 見せる大きさが変わった画像を読み直す。
pub fn read_again(data: &[u8], _max: u16) -> Option<ruvo_render_cpu::DecodedImage> {
	read_picture(data).ok().map(Into::into)
}

/// 同梱画像とデータ URL から渡されたバイト列を同じ制限で展開する。
pub fn read_picture(data: &[u8]) -> Result<Pixels, String> {
	use image::ImageDecoder;

	let source = std::io::Cursor::new(data);

	if !data.starts_with(b"\xff\xd8\xff") {
		return read_png(source);
	}

	let decoder =
		image::codecs::jpeg::JpegDecoder::new(source).map_err(|error| error.to_string())?;
	let (width, height) = decoder.dimensions();

	if u64::from(width) * u64::from(height) > MAX_PIXELS {
		return Err(msg!("image.too_large").to_owned());
	}

	let image = image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
	let side = |length: u32| u16::try_from(length).map_err(|_| msg!("image.too_large").to_owned());

	Ok(Pixels {
		width: side(width)?,
		height: side(height)?,
		data: image.into_rgba8().into_raw(),
	})
}

/// PNGを、アルファを乗算済みのRGBA8として読む。
pub fn read_png(source: impl BufRead + Seek) -> Result<Pixels, String> {
	let mut decoder = png::Decoder::new(source);

	decoder.set_transformations(
		png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
	);
	let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
	let (width, height) = reader.info().size();

	if u64::from(width) * u64::from(height) > MAX_PIXELS {
		return Err(msg!("image.too_large").to_owned());
	}

	let size = reader.output_buffer_size().ok_or(msg!("image.too_large"))?;
	let mut buffer = vec![0; size];
	let info = reader
		.next_frame(&mut buffer)
		.map_err(|error| error.to_string())?;

	buffer.truncate(info.buffer_size());
	let premultiply =
		|value: u8, alpha: u8| ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8;
	let data = match info.color_type {
		png::ColorType::Rgba => buffer
			.as_chunks::<4>()
			.0
			.iter()
			.flat_map(|p| {
				[
					premultiply(p[0], p[3]),
					premultiply(p[1], p[3]),
					premultiply(p[2], p[3]),
					p[3],
				]
			})
			.collect(),
		png::ColorType::GrayscaleAlpha => buffer
			.as_chunks::<2>()
			.0
			.iter()
			.flat_map(|p| {
				let gray = premultiply(p[0], p[1]);

				[gray, gray, gray, p[1]]
			})
			.collect(),
		other => return Err(msg!("image.color", format!("{other:?}"))),
	};
	let side = |length: u32| u16::try_from(length).map_err(|_| msg!("image.too_large").to_owned());

	Ok(Pixels {
		width: side(info.width)?,
		height: side(info.height)?,
		data,
	})
}

/// 不透明な画面をPNGで保存する。読む側が途中の内容を見ないように、書き終えてから置き換える。
pub fn write_png(path: &Path, width: u32, height: u32, pixels: &[u8]) -> std::io::Result<()> {
	let partial = path.with_extension("png.part");
	let file = BufWriter::new(File::create(&partial)?);
	let mut encoder = png::Encoder::new(file, width, height);

	encoder.set_color(png::ColorType::Rgba);
	encoder.set_depth(png::BitDepth::Eight);
	let mut writer = encoder.write_header()?;

	writer.write_image_data(pixels)?;
	writer.finish()?;
	std::fs::rename(partial, path)
}
