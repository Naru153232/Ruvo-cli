//! 描いた画素をウィンドウに表示する。
//!
//! 主な機能
//! - Wayland と X11 の共有メモリの面の用意
//! - RGBA の画素から、画面の形式への変換

use ruvo_platform::msg;
use std::num::NonZeroU32;
use std::rc::Rc;

use softbuffer::{Context, SoftBufferError, Surface};
use winit::window::Window;

type WindowSurface = Surface<Rc<Window>, Rc<Window>>;

/// ウィンドウの描画面。失ったときは、次に描くときに作り直す。
pub struct Canvas {
	window: Rc<Window>,
	surface: Option<WindowSurface>,
}

impl Canvas {
	/// 面は最初に描くときに作る。
	pub fn new(window: Rc<Window>) -> Self {
		Self {
			window,
			surface: None,
		}
	}

	/// 左上から並ぶ RGBA8 の画素を表示する。失敗したら面を捨てる。
	pub fn present(&mut self, width: u32, height: u32, pixels: &[u8]) -> Result<(), String> {
		let result = self.try_present(width, height, pixels);

		if result.is_err() {
			self.surface = None;
		}

		result.map_err(|error| msg!("screen.show_size_error", width, height, error))
	}

	/// 面の大きさを合わせ、画素を写して表示する。
	fn try_present(
		&mut self,
		width: u32,
		height: u32,
		pixels: &[u8],
	) -> Result<(), SoftBufferError> {
		let (Some(columns), Some(rows)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
			return Ok(());
		};
		let surface = match &mut self.surface {
			Some(surface) => surface,
			empty => {
				let context = Context::new(self.window.clone())?;

				empty.insert(Surface::new(&context, self.window.clone())?)
			}
		};

		surface.resize(columns, rows)?;
		let mut buffer = surface.buffer_mut()?;

		for (target, source) in buffer.iter_mut().zip(pixels.as_chunks::<4>().0) {
			let [red, green, blue, _] = *source;

			*target = u32::from_be_bytes([0, red, green, blue]);
		}

		// Wayland では、これを呼んでおくと次の描画の依頼が画面の更新に合わせて届く。
		self.window.pre_present_notify();
		buffer.present()
	}
}
