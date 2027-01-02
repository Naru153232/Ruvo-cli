//! 画像ファイルを、描画に使う画素へ展開する。
//!
//! 主な機能
//! - Windows が読める形式の展開と、乗算済み RGBA8 への変換

use ruvo_desktop::{MAX_SIDE, Picture, fit_within};
use ruvo_platform::Size;
use windows::Win32::Graphics::Imaging::{
	CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPRGBA, IWICImagingFactory,
	WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
	WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Result;

/// ファイルの中身を展開する。読めない形式なら `None`。
pub fn decode(data: &[u8]) -> Option<Picture> {
	decode_within(data, MAX_SIDE)
}

/// 長い辺が `max` 画素に収まるように展開する。読めない形式なら `None`。
pub fn decode_within(data: &[u8], max: u16) -> Option<Picture> {
	read(data, max).ok().flatten()
}

/// WIC で展開する。`max` より大きい画像は、展開しながら縮める。
fn read(data: &[u8], max: u16) -> Result<Option<Picture>> {
	// SAFETY: COM はメインスレッドで初期化済みである。data は、それを読む部品がすべて破棄される
	// この関数の終わりまで有効で、画素の書き込み先の長さはスライスが伝える。
	unsafe {
		let factory: IWICImagingFactory =
			CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
		let stream = factory.CreateStream()?;

		stream.InitializeFromMemory(data)?;

		let decoder = factory.CreateDecoderFromStream(
			&stream,
			std::ptr::null(),
			WICDecodeMetadataCacheOnDemand,
		)?;
		let frame = decoder.GetFrame(0)?;
		let (mut original_width, mut original_height) = (0, 0);

		frame.GetSize(&mut original_width, &mut original_height)?;

		let Some((width, height)) = fit_within(original_width, original_height, max) else {
			return Ok(None);
		};
		let converter = factory.CreateFormatConverter()?;

		// 透明な部分の色がにじまないように、乗算済みに直してから縮める。
		converter.Initialize(
			&frame,
			&GUID_WICPixelFormat32bppPRGBA,
			WICBitmapDitherTypeNone,
			None,
			0.0,
			WICBitmapPaletteTypeCustom,
		)?;

		let row = u32::from(width) * 4;
		let mut pixels = vec![0u8; row as usize * usize::from(height)];

		if (original_width, original_height) == (width.into(), height.into()) {
			converter.CopyPixels(std::ptr::null(), row, &mut pixels)?;
		} else {
			let scaler = factory.CreateBitmapScaler()?;

			scaler.Initialize(
				&converter,
				width.into(),
				height.into(),
				WICBitmapInterpolationModeFant,
			)?;
			scaler.CopyPixels(std::ptr::null(), row, &mut pixels)?;
		}

		Ok(Some(Picture {
			width,
			height,
			pixels,
			size: Size {
				width: original_width as f32,
				height: original_height as f32,
			},
		}))
	}
}
