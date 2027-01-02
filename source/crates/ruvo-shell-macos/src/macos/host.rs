//! Engine と、macOS で使う部品を組み合わせる。
//!
//! 主な機能
//! - JavaScriptCore、文字の配置、CPU 描画を渡して Engine を作る
//! - 開発サーバーから届いたメッセージの解釈
//! - 画像の受け渡しと、1画面分の描画

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_host_apple::AppleEngine;
use ruvo_platform::{Event, ImageId, ScriptError, Viewport};
#[cfg(feature = "development")]
use ruvo_protocol::ServerMessage;
use ruvo_render_cpu::{CpuRenderer, ImageBatch};
use ruvo_text_parley::ParleyText;

use super::platform::{MacPlatform, Requests};
use super::surface;

pub type MacEngine = AppleEngine<MacPlatform, ParleyText>;

/// 描いた画面と、OS のガラスより手前の面。ガラスがなければ後ろの値は None。
pub type Images = (CFRetained<CGImage>, Option<CFRetained<CGImage>>);

/// 動いている Engine と描画先。
pub struct Host {
	/// バックグラウンド移行や画面更新では残し、ホストを捨てるときだけ未完の依頼を止める。
	#[cfg(feature = "native")]
	native: Rc<ruvo_native_apple::NativeCalls>,
	pub engine: MacEngine,
	requests: Rc<RefCell<Requests>>,
	renderer: CpuRenderer,
	/// 最後の描画が途中で終わり、命令が同じでも次に描き直すか。
	stale: bool,
}

impl Host {
	/// Engine を作る。SDK が起動時に読むため、画面の大きさは決まっている必要がある。
	pub fn new(
		viewport: Viewport,
		#[cfg(feature = "media")] media: ruvo_media_apple::Players,
		#[cfg(feature = "development")] link: Option<Rc<DevLink>>,
	) -> Result<Self, ScriptError> {
		let requests = Rc::<RefCell<Requests>>::default();
		let platform = MacPlatform::new(
			requests.clone(),
			#[cfg(feature = "media")]
			media,
			#[cfg(feature = "development")]
			link,
		);
		let text = ParleyText::new();
		let engine = super::build_mode::engine(platform, text, viewport)?;
		let mut renderer = CpuRenderer::default();

		renderer.set_decoder(Rc::new(super::picture::decode_again));

		Ok(Self {
			#[cfg(feature = "native")]
			native: Default::default(),
			engine,
			requests,
			renderer,
			stale: true,
		})
	}

	/// たまった依頼を取り出す。
	pub fn take_requests(&mut self) -> Requests {
		// エラーは OS の警告で出す。借用は Engine を呼ぶ前に終える。
		let update = self.requests.borrow_mut().update.take();
		let update = self.engine.present_diagnostic(update);
		let mut requests = self.requests.borrow_mut();

		requests.update = update;

		#[cfg(feature = "native")]
		{
			requests.native = Rc::downgrade(&self.native);
		}

		std::mem::take(&mut *requests)
	}

	/// 開発サーバーから届いた更新を適用する。
	#[cfg(feature = "development")]
	pub fn receive(&mut self, json: &str) {
		match ServerMessage::from_json(json) {
			Ok(ServerMessage::Update(update)) => self.engine.apply_update(update),
			Ok(ServerMessage::Diagnostic { message }) => {
				self.requests.borrow_mut().update = Some(message.map_or(Ok(()), Err));
			}
			Err(error) => eprintln!("[error] {}", msg!("dev.bad_message", error)),
		}
	}

	/// 展開した画像を描画側に渡し、結果を Engine に返す。
	pub fn finish_images(&mut self, images: ImageBatch) {
		for (id, result) in images.install(&mut self.renderer, || msg!("image.pass").to_owned()) {
			self.engine.handle(Event::ImageLoaded { id, result });
		}
	}

	/// 使わなくなった画像を捨てる。
	pub fn release_images(&mut self, ids: &[ImageId]) {
		for id in ids {
			self.renderer.remove_image(*id);
		}
	}

	/// レイヤー上の画像と読み込み済みの素材を残し、再生成できる描画領域を手放す。
	pub fn release_drawing_buffers(&mut self) {
		self.renderer.trim();
		surface::trim();
	}

	/// OS がメモリ不足を知らせた。アプリに伝え、作り直せるものを手放す。
	pub fn release_memory(&mut self) {
		self.engine.handle(Event::MemoryWarning);
		self.release_drawing_buffers();
	}

	/// 今の画面を描く。作れなければ None。
	///
	/// `keeps` は、前に描いた画像をまだ表示しているか。表示していて画素の変わる更新もなければ、
	/// 描かずに中の値を None にする。
	pub fn draw(&mut self, keeps: bool) -> Option<Option<Images>> {
		self.engine.enable_scroll_layer();
		self.engine.snapshot_frame();
		let changed = self.engine.take_repaint() || self.stale;

		self.renderer.set_scroll_layer(self.engine.scroll_layer());

		if keeps && !changed {
			return Some(None);
		}

		self.stale = true;
		let scene = self.engine.last_frame();
		let Some(image) = surface::image(&mut self.renderer, scene) else {
			let (width, height) = CpuRenderer::dimensions(scene);

			eprintln!("[error] {}", msg!("screen.show_size_named", width, height));
			return None;
		};
		let glass = self.engine.glass_layer();
		let top = glass.and_then(|top| surface::image(&mut self.renderer, top));

		// 手前の面だけを作れなかったときも、次の描画でやり直す。
		self.stale = glass.is_some() && top.is_none();
		Some(Some((image, top)))
	}
}
