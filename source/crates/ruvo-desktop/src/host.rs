//! Engine と、デスクトップで使う部品を組み合わせる。
//!
//! 主な機能
//! - QuickJS、文字の配置、CPU 描画を渡して Engine を作る
//! - 開発サーバーから届いたメッセージの解釈
//! - 画像の受け渡しと、1画面分の描画

use ruvo_platform::msg;
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_engine::Engine;
use ruvo_js_quickjs::QuickJsEngine;
use ruvo_platform::{Event, ScriptError, Viewport};
#[cfg(feature = "development")]
use ruvo_protocol::ServerMessage;
use ruvo_render_cpu::CpuRenderer;
use ruvo_text_parley::ParleyText;

#[cfg(not(feature = "development"))]
use crate::bundle::Bundle;
#[cfg(feature = "native")]
use crate::native::Outcome;
use crate::platform::{DesktopPlatform, Os, Requests};

pub type DesktopEngine = Engine<DesktopPlatform, QuickJsEngine, ParleyText>;

/// 文字の処理を用意し、利用者の言語を伝える。
fn text_system(os: &dyn Os) -> ParleyText {
	let mut text = ParleyText::new();

	if let Some(language) = os.language() {
		text.set_language(&language);
		ruvo_platform::message::set_language(&language);
	}

	text
}

/// 動いている Engine と描画先。
pub struct Host {
	pub engine: DesktopEngine,
	requests: Rc<RefCell<Requests>>,
	renderer: CpuRenderer,
}

impl Host {
	/// 開発版の Engine を作る。アプリのコードは、後から [`Self::receive`] で受け取る。
	#[cfg(feature = "development")]
	pub fn new(
		os: Box<dyn Os>,
		viewport: Viewport,
		link: Option<Rc<DevLink>>,
	) -> Result<Self, ScriptError> {
		let requests = Rc::<RefCell<Requests>>::default();
		let text = text_system(os.as_ref());
		let platform = DesktopPlatform::new(os, requests.clone(), link);
		let engine = Engine::new(platform, QuickJsEngine::new()?, text, viewport)?;

		Ok(Self::with(engine, requests))
	}

	/// 同梱したアプリだけを動かす、配布版の Engine を作る。
	#[cfg(not(feature = "development"))]
	pub fn new(os: Box<dyn Os>, viewport: Viewport, bundle: &Bundle) -> Result<Self, ScriptError> {
		let files = bundle.take_files().ok_or_else(|| ScriptError {
			message: msg!("app.bundle_once").to_owned(),
			..Default::default()
		})?;
		let requests = Rc::<RefCell<Requests>>::default();
		let text = text_system(os.as_ref());
		let platform = DesktopPlatform::new(os, requests.clone(), &bundle.identifier);
		let engine = Engine::from_files(
			platform,
			QuickJsEngine::new()?,
			text,
			viewport,
			&files.script,
			&files.resources,
		)?;

		Ok(Self::with(engine, requests))
	}

	/// 描画の領域を足す。
	fn with(engine: DesktopEngine, requests: Rc<RefCell<Requests>>) -> Self {
		Self {
			engine,
			requests,
			renderer: CpuRenderer::default(),
		}
	}

	/// Engine に処理をさせ、その間に出た依頼と一緒に返す。
	///
	/// 画像などの結果を返すと新しい依頼が出ることがあるので、なくなるまで繰り返す。呼び出し元は、
	/// 依頼を OS に反映する前にこの [`Host`] の借用を終えること。
	pub fn run<R>(&mut self, action: impl FnOnce(&mut Self) -> R) -> (R, Requests) {
		let result = action(self);

		while self.finish_images() || self.finish_native() {}

		// エラーを OS の警告で出せる端末(Windows)では、ここで警告にする。
		let update = self.requests.borrow_mut().update.take();
		let update = self.engine.present_diagnostic(update);
		self.requests.borrow_mut().update = update;

		(result, self.requests.take())
	}

	/// たまった画像を描画側に渡し、結果を Engine に返す。画像があったかを返す。
	fn finish_images(&mut self) -> bool {
		let (images, released) = {
			let mut requests = self.requests.borrow_mut();

			(
				std::mem::take(&mut requests.images),
				std::mem::take(&mut requests.released),
			)
		};

		if images.is_empty() && released.is_empty() {
			return false;
		}

		for (id, result) in images.install(&mut self.renderer, || msg!("image.pass").to_owned()) {
			self.engine.handle(Event::ImageLoaded { id, result });
		}

		// 読み込みと解放が同時に届くことがあるので、解放を後にする。
		for id in released {
			self.renderer.remove_image(id);
		}

		true
	}

	/// C++ のコードとバックグラウンド処理から届いたものを Engine に渡す。あったかを返す。
	#[cfg(feature = "native")]
	fn finish_native(&mut self) -> bool {
		let outcomes = crate::native::take();
		let found = !outcomes.is_empty();

		for outcome in outcomes {
			match outcome {
				Outcome::Reply(token, result) => self.engine.complete_service(token, result),
				#[cfg(feature = "notifications")]
				Outcome::Notification(token, result) => {
					self.engine.complete_notification(token, result);
				}
				Outcome::Event { module, name, data } => {
					self.engine.native_event(&module, &name, &data);
				}
			}
		}

		found
	}

	/// どちらも含まない構成では、届くものがない。
	#[cfg(not(feature = "native"))]
	fn finish_native(&mut self) -> bool {
		false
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

	/// 今の画面を `pixels` に描き、物理ピクセルの幅と高さを返す。
	///
	/// 画素はアルファ乗算済みの RGBA8 で、左上から行の順に並ぶ。1行は `幅 * 4` バイトで、
	/// 余白はない。背景まで塗るので、すべて不透明とみなしてよい。描く必要があるかは
	/// [`Requests::frame`] で分かる。
	pub fn draw(&mut self, pixels: &mut Vec<u8>) -> Option<(u16, u16)> {
		let scene = self.engine.snapshot_frame();
		let (width, height) = CpuRenderer::dimensions(scene);

		pixels.resize(usize::from(width) * usize::from(height) * 4, 0);

		if !self.renderer.draw_into(scene, pixels) {
			eprintln!("[error] {}", msg!("screen.draw", width, height));
			return None;
		}

		Some((width, height))
	}

	/// 読み込み済みの素材を残し、作り直せる描画領域を手放す。
	pub fn release_drawing_buffers(&mut self) {
		self.renderer.trim();
	}
}
