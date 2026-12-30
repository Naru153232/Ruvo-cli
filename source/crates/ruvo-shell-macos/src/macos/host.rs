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
use ruvo_engine::Engine;
use ruvo_js_jsc::JscEngine;
use ruvo_platform::{Event, ImageId, ScriptError, Viewport};
#[cfg(feature = "development")]
use ruvo_protocol::ServerMessage;
use ruvo_render_cpu::{CpuRenderer, ImageBatch};
use ruvo_text_parley::ParleyText;

use super::platform::{MacPlatform, Requests};
use super::surface;

pub type MacEngine = Engine<MacPlatform, JscEngine, ParleyText>;

/// 動いている Engine と描画先。
pub struct Host {
	pub engine: MacEngine,
	requests: Rc<RefCell<Requests>>,
	renderer: CpuRenderer,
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
		#[cfg(feature = "development")]
		let engine = Engine::new(platform, JscEngine::new()?, text, viewport)?;
		#[cfg(not(feature = "development"))]
		let engine = {
			let (script, resources) = read_bundle().map_err(|error| ScriptError {
				message: msg!("app.bundle_read", error),
				..Default::default()
			})?;

			Engine::from_files(
				platform,
				JscEngine::new()?,
				text,
				viewport,
				&script,
				&resources,
			)?
		};

		Ok(Self {
			engine,
			requests,
			renderer: CpuRenderer::default(),
		})
	}

	/// たまった依頼を取り出す。
	pub fn take_requests(&mut self) -> Requests {
		// エラーは OS の警告で出す。借用は Engine を呼ぶ前に終える。
		let update = self.requests.borrow_mut().update.take();
		let update = self.engine.present_diagnostic(update);
		self.requests.borrow_mut().update = update;

		self.requests.take()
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
	}

	/// 今の画面を描く。
	pub fn draw(&mut self) -> Option<CFRetained<CGImage>> {
		let scene = self.engine.snapshot_frame();
		let image = surface::image(&mut self.renderer, scene);

		if image.is_none() {
			let (width, height) = CpuRenderer::dimensions(scene);

			eprintln!("[error] {}", msg!("screen.show_size_named", width, height));
		}

		image
	}

	/// [`Self::draw`] で描いた画面の、OS のガラスより手前の面を描く。ガラスがなければ None。
	pub fn glass_top(&mut self) -> Option<CFRetained<CGImage>> {
		surface::image(&mut self.renderer, self.engine.glass_layer()?)
	}
}

/// アプリのリソースだけを読み、作業ディレクトリや外部の設定は参照しない。
#[cfg(not(feature = "development"))]
fn read_bundle() -> std::io::Result<(String, Vec<u8>)> {
	let path = objc2_foundation::NSBundle::mainBundle()
		.resourcePath()
		.ok_or_else(|| std::io::Error::other(msg!("app.no_resources")))?;
	let root = std::path::PathBuf::from(path.to_string());

	Ok((
		std::fs::read_to_string(root.join("application.js"))?,
		std::fs::read(root.join("resources.json"))?,
	))
}
