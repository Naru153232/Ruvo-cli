//! 描いた画素をウィンドウに表示する。
//!
//! 主な機能
//! - RGBA の画素の、並べ替えなしでの転送
//! - まだ描いていない部分の塗りつぶし
//! - 重ねた部品の背景にする、画面の一部の転送

use std::hash::{DefaultHasher, Hasher};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
	BI_BITFIELDS, BITMAPINFO, BITMAPV4HEADER, BeginPaint, COLOR_WINDOW, DIB_RGB_COLORS, EndPaint,
	FillRect, GetSysColorBrush, HDC, PAINTSTRUCT, SetDIBitsToDevice,
};

use super::window::Window;

/// RGBA8 を上の行から並べた画像の形式を返す。
///
/// 1画素を32ビットの数として読むと、赤が最下位になる。GDI には色ごとの位置を伝えれば、
/// 画素を並べ替えずに渡せる。
fn format((width, height): (u16, u16)) -> BITMAPV4HEADER {
	BITMAPV4HEADER {
		bV4Size: size_of::<BITMAPV4HEADER>() as u32,
		bV4Width: width.into(),
		// 負の高さは、上の行から並ぶことを表す。
		bV4Height: -i32::from(height),
		bV4Planes: 1,
		bV4BitCount: 32,
		bV4V4Compression: BI_BITFIELDS,
		bV4RedMask: 0x0000_00ff,
		bV4GreenMask: 0x0000_ff00,
		bV4BlueMask: 0x00ff_0000,
		..Default::default()
	}
}

/// 0 から `limit` までに収めた、`start` から `length` の範囲。
fn within(start: i32, length: i32, limit: u16) -> std::ops::Range<usize> {
	let end = (start + length).clamp(0, limit.into());

	start.clamp(0, end) as usize..end as usize
}

impl Window {
	/// 画面の画素のうち、`area` (左、上、幅、高さ) に入る行の、行ごとのバイトの範囲を返す。
	fn rows(
		&self,
		[x, y, width, height]: [i32; 4],
	) -> impl Iterator<Item = std::ops::Range<usize>> {
		let (across, down) = self.painted.get();
		let columns = within(x, width, across);
		let stride = usize::from(across) * 4;

		within(y, height, down)
			.map(move |row| row * stride + columns.start * 4..row * stride + columns.end * 4)
	}

	/// `area` に見えている画素の指紋を返す。重ねた部品の背景が変わったかを調べるのに使う。
	pub fn area_hash(&self, area: [i32; 4]) -> u64 {
		let pixels = self.pixels.borrow();
		let mut hasher = DefaultHasher::new();

		for row in self.rows(area) {
			hasher.write(pixels.get(row).unwrap_or_default());
		}

		hasher.finish()
	}

	/// `area` に見えている画素を、`context` の左上から描く。画素のない部分は触らない。
	pub fn paint_area(&self, context: HDC, area: [i32; 4]) {
		let pixels = self.pixels.borrow();
		let mut copied = Vec::new();

		for row in self.rows(area) {
			copied.extend_from_slice(pixels.get(row).unwrap_or_default());
		}

		let (across, down) = self.painted.get();
		let columns = within(area[0], area[2], across);
		let lines = within(area[1], area[3], down);

		if copied.is_empty() || copied.len() != columns.len() * lines.len() * 4 {
			return;
		}

		let (width, height) = (columns.len() as u16, lines.len() as u16);
		let format = format((width, height));

		// SAFETY: 画素は width × height × 4 バイトあることを確かめ、転送が終わるまで保持する。
		// BITMAPV4HEADER は BITMAPINFOHEADER の拡張として、大きさで区別される。
		unsafe {
			SetDIBitsToDevice(
				context,
				columns.start as i32 - area[0],
				lines.start as i32 - area[1],
				width.into(),
				height.into(),
				0,
				0,
				0,
				height.into(),
				copied.as_ptr().cast(),
				(&raw const format).cast::<BITMAPINFO>(),
				DIB_RGB_COLORS,
			);
		}
	}

	/// `WM_PAINT` に答え、最後に描いた画面を表示する。
	pub fn paint(&self) {
		let (width, height) = self.painted.get();
		let (right, bottom) = self.client_size();
		let pixels = self.pixels.borrow();
		let is_ready =
			!pixels.is_empty() && pixels.len() == usize::from(width) * usize::from(height) * 4;

		if !is_ready {
			self.missed.set(true);
		}

		let shown = if is_ready {
			(width.into(), height.into())
		} else {
			(0, 0)
		};
		// 画像の右と下に残る部分。大きさが合っていれば空になる。
		let rest = [
			RECT {
				left: shown.0,
				top: 0,
				right,
				bottom,
			},
			RECT {
				left: 0,
				top: shown.1,
				right,
				bottom,
			},
		];
		let mut state = PAINTSTRUCT::default();

		// SAFETY: WM_PAINT の処理中に BeginPaint と EndPaint を対で呼ぶ。画素は width × height × 4
		// バイトあることを確かめており、転送が終わるまで借用を続ける。BITMAPV4HEADER は、
		// BITMAPINFO の先頭にある BITMAPINFOHEADER の拡張として、大きさで区別される。
		unsafe {
			let context = BeginPaint(self.handle.get(), &mut state);

			if is_ready {
				let format = format((width, height));

				SetDIBitsToDevice(
					context,
					0,
					0,
					width.into(),
					height.into(),
					0,
					0,
					0,
					height.into(),
					pixels.as_ptr().cast(),
					(&raw const format).cast::<BITMAPINFO>(),
					DIB_RGB_COLORS,
				);
			}

			for area in &rest {
				if area.left < area.right && area.top < area.bottom {
					FillRect(context, area, GetSysColorBrush(COLOR_WINDOW));
				}
			}

			let _ = EndPaint(self.handle.get(), &state);
		}
	}
}
