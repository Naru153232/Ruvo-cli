//! Engine と、iOS で使う部品を組み合わせる。
//!
//! 主な機能
//! - JavaScriptCore、文字の配置、CPU 描画を渡して Engine を作る
//! - 開発サーバーから届いたメッセージの解釈
//! - 1画面分の描画

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "native")]
use base64::Engine as _;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::NSLocale;
use objc2_quartz_core::CALayer;
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_engine::Engine;
use ruvo_js_jsc::JscEngine;
use ruvo_platform::{Event, ImageId, NodeId, Scene, ScriptError, Size, Viewport};
use ruvo_render_cpu::{CpuRenderer, DecodedImage as Picture};
use ruvo_text_parley::ParleyText;

use super::moving::Moving;
use super::platform::{IosPlatform, Requests};
use super::surface;

pub type IosEngine = Engine<IosPlatform, JscEngine, ParleyText>;

/// 動いている Engine と描画先。
pub struct Host {
	pub engine: IosEngine,
	requests: Rc<RefCell<Requests>>,
	renderer: CpuRenderer,
	/// 動いている画面を重ねるレイヤー。
	moving: Option<Moving>,
	/// 画面が動いている間の、表示中の下の面とガラスより手前の面。同じ命令なら描き直さない。
	base: Option<Scene>,
	top: Option<Scene>,
}

impl Host {
	/// Engine を作る。SDK が起動時に読むため、画面の大きさは決まっている必要がある。
	pub fn new(
		viewport: Viewport,
		#[cfg(feature = "media")] media: ruvo_media_apple::Players,
		#[cfg(feature = "development")] link: Option<Rc<DevLink>>,
	) -> Result<Self, ScriptError> {
		let requests = Rc::<RefCell<Requests>>::default();
		let platform = IosPlatform::new(
			requests.clone(),
			#[cfg(feature = "media")]
			media,
			#[cfg(feature = "development")]
			link,
		);
		let mut text = ParleyText::new();

		// 漢字だけの文字列でも、利用者の言語の字形で表示する。
		if let Some(language) = NSLocale::preferredLanguages().firstObject() {
			text.set_language(&language.to_string());
			ruvo_platform::message::set_language(&language.to_string());
		}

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
			renderer: CpuRenderer::new(),
			moving: None,
			base: None,
			top: None,
		})
	}

	/// 開発サーバーから届いた診断を預かる。`None` なら消す。
	#[cfg(feature = "development")]
	pub fn diagnose(&mut self, message: Option<String>) {
		self.requests.borrow_mut().update = Some(message.map_or(Ok(()), Err));
	}

	/// 初回起動で画面が操作可能になるまで、通知センターへの設定照会を保留する。
	/// 照会は元の待ち行列に残すので、前面に出る前の中止にも同じ番号を使える。
	pub fn take_requests(&mut self, active: bool) -> Requests {
		// エラーは OS の警告で出す。借用は Engine を呼ぶ前に終える。
		let update = self.requests.borrow_mut().update.take();
		let update = self.engine.present_diagnostic(update);
		self.requests.borrow_mut().update = update;

		#[cfg(feature = "notifications")]
		if !active {
			let mut ready = self.requests.take();

			self.requests.borrow_mut().notification = ready.notification.take_if(|item| {
				use ruvo_platform::NotificationAction::*;

				// 照会、取り消し、バッジは許可画面を出さないので、前面に出る前でも始める。
				matches!(item.action, Query | Cancel(_) | Badge(_))
			});
			return ready;
		}

		#[cfg(not(feature = "notifications"))]
		let _ = active;

		let ready = self.requests.take();

		#[cfg(feature = "native")]
		let mut ready = ready;
		#[cfg(feature = "native")]
		for (overlay, _) in ready.overlays.iter_mut().flatten() {
			attach_icons(&mut self.renderer, &mut overlay.content);
		}

		ready
	}

	/// 別のスレッドで展開した結果を受け取る。待つ間に解放された画像は捨てる。
	pub fn image_decoded(&mut self, id: ImageId, result: Result<Picture, String>) {
		let users = self.engine.platform_mut().decoding.finish(id);

		self.requests.borrow_mut().images.push_shared(users, result);
	}

	/// 展開した画像を描画側に渡し、結果を Engine に返す。
	///
	/// 結果を受けて Engine がさらに画像を頼むことがあるので、なくなるまで続ける。
	pub fn deliver_images(&mut self) {
		loop {
			let images = std::mem::take(&mut self.requests.borrow_mut().images);

			if images.is_empty() {
				break;
			}

			// 画素が入れ替わると、同じ命令でも見た目が変わる。
			self.forget_drawn();

			for (id, result) in images.install(&mut self.renderer, || msg!("image.pass").to_owned())
			{
				self.engine.handle(Event::ImageLoaded { id, result });
			}
		}

		let mut requests = self.requests.borrow_mut();

		for id in std::mem::take(&mut requests.released) {
			self.renderer.remove_image(id);
		}
	}

	/// 今の画面を描き、レイヤーに渡せたかを返す。
	///
	/// 画面が動いている間は、命令が前と同じ面を描き直さず、手前のレイヤーを動かすだけにする。
	///
	/// OS に任せる移り変わりがあれば、新しい画素を渡す前に `leaving` を呼ぶ。
	pub fn draw(&mut self, layer: &CALayer, leaving: impl FnOnce(&str)) -> bool {
		self.engine.frame();

		if let Some(kind) = self.engine.take_transition() {
			leaving(&kind);
		}

		let scene = self.engine.last_frame();
		let front = self.engine.front();
		// 下の面と手前のレイヤーは、同じ画面の更新で差し替える。
		let _batch = surface::batch();

		if front.is_none() || self.base.as_ref() != Some(scene) {
			let Some(image) = surface::image(&mut self.renderer, scene) else {
				let (width, height) = CpuRenderer::dimensions(scene);

				eprintln!("[error] {}", msg!("screen.show_size", width, height));
				return false;
			};

			surface::present(layer, &image);
			self.base = front.map(|_| scene.clone());
		}

		match front {
			Some(front) => {
				let moving = self.moving.get_or_insert_with(|| Moving::new(layer));

				moving.show(&mut self.renderer, front);
			}
			None => self.moving = None,
		}

		true
	}

	/// [`Self::draw`] で描いた画面の、OS のガラスより手前の面を描く。前のままでよければ None、
	/// ガラスがなければ中の値が None。
	/// メニューの `preview` を画像にする。大きさは論理ピクセル。指定がなければ `None`。
	pub fn menu_preview(&mut self, id: NodeId) -> Option<(CFRetained<CGImage>, Size, f32)> {
		let scene = self.engine.context_menu_preview(id)?;
		let image = surface::image(&mut self.renderer, &scene)?;

		Some((image, scene.size, scene.scale))
	}

	pub fn glass_top(&mut self) -> Option<Option<CFRetained<CGImage>>> {
		let moving = self.engine.front().is_some();
		let Some(top) = self.engine.glass_layer() else {
			self.top = None;
			return Some(None);
		};

		if moving && self.top.as_ref() == Some(top) {
			return None;
		}

		let image = surface::image(&mut self.renderer, top);

		self.top = moving.then(|| top.clone());
		Some(image)
	}

	/// 次の描画で、必ず全部の面を描き直す。
	fn forget_drawn(&mut self) {
		self.base = None;
		self.top = None;

		if let Some(moving) = &mut self.moving {
			moving.forget();
		}
	}

	/// 作り直せるものを捨てる。
	pub fn release_memory(&mut self) {
		self.engine.handle(Event::MemoryWarning);
		self.release_drawing_buffers();
	}

	/// レイヤーが最後の画像を保持するため、背面で描画用の作業領域を手放せる。
	pub fn release_drawing_buffers(&mut self) {
		self.forget_drawn();
		self.renderer.trim();
	}
}

/// OS の部品に渡す絵柄を画素にして、部品の値の先頭に `icons` として足す。
///
/// 1 つの絵柄は `[幅, 高さ, 倍率, RGBA8 の base64]`。アルファは乗算済み。
#[cfg(feature = "native")]
fn attach_icons(renderer: &mut CpuRenderer, content: &mut ruvo_platform::OverlayContent) {
	let ruvo_platform::OverlayContent::Native { data, icons, .. } = content else {
		return;
	};

	if icons.is_empty() || !data.starts_with("{\"") {
		return;
	}

	let list: Vec<String> = icons
		.iter()
		.map(|icon| {
			let Some(scene) = icon else {
				return "null".to_owned();
			};
			let (width, height) = CpuRenderer::dimensions(scene);
			let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];

			if !renderer.draw_into(scene, &mut pixels) {
				return "null".to_owned();
			}

			let encoded = base64::engine::general_purpose::STANDARD.encode(&pixels);

			format!("[{width},{height},{},\"{encoded}\"]", scene.scale)
		})
		.collect();

	data.insert_str(1, &format!("\"icons\":[{}],", list.join(",")));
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
