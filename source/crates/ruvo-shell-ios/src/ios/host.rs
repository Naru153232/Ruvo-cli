//! Engine と、iOS で使う部品を組み合わせる。
//!
//! 主な機能
//! - JavaScriptCore、文字の配置、CPU 描画を渡して Engine を作る
//! - 開発サーバーから届いたメッセージの解釈
//! - 1画面分の描画

use ruvo_platform::msg;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[cfg(feature = "native")]
use base64::Engine as _;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::NSLocale;
#[cfg(feature = "development")]
use ruvo_dev_client::DevLink;
use ruvo_host_apple::AppleEngine;
use ruvo_platform::{Event, ImageId, NodeId, Scene, ScriptError, SemanticsNode, Size, Viewport};
use ruvo_render_cpu::{CpuRenderer, DecodedImage as Picture};
use ruvo_text_parley::ParleyText;

use super::moving::Prepared;
use super::platform::{IosPlatform, Requests};
use super::surface;

/// 展開した画像の画素の合計の上限。超えると、画面外の画像から手放す。
const IMAGE_BYTES: usize = 96 * 1024 * 1024;

pub type IosEngine = AppleEngine<IosPlatform, ParleyText>;

/// ガラスごとに置く画像。差し替える分だけを渡し、消すときは None とする。
pub(super) type GlassUpdates = Vec<(NodeId, Option<CFRetained<CGImage>>)>;

/// UIKit に渡す一画面分の値。ホストからの借用を残さない。
pub(super) struct Frame {
	pub transition: Option<String>,
	pub image: Option<CFRetained<CGImage>>,
	pub moving: Option<Prepared>,
	pub top: Option<Option<CFRetained<CGImage>>>,
	pub nodes: Option<Vec<SemanticsNode>>,
	pub children: GlassUpdates,
}

/// 動いている Engine と描画先。
pub struct Host {
	/// バックグラウンド移行や画面更新では残し、ホストを捨てるときだけ未完の依頼を止める。
	#[cfg(feature = "native")]
	native: Rc<ruvo_native_apple::NativeCalls>,
	pub engine: IosEngine,
	requests: Rc<RefCell<Requests>>,
	renderer: CpuRenderer,
	/// 動いている画面に最後に置いた画素の命令。
	moving: Option<Scene>,
	/// 画面が動いている間の、表示中の下の面とガラスより手前の面。同じ命令なら描き直さない。
	base: Option<Scene>,
	top: Option<Scene>,
	/// ガラスの中身だけが変わったときも、前回と異なる分だけ描く。
	children: HashMap<NodeId, (Scene, bool)>,
	/// レイヤーの画素を信用できず、命令が同じでも次に全部を描くか。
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

		let mut engine = super::build_mode::engine(platform, text, viewport)?;
		let mut renderer = CpuRenderer::new();

		engine.enable_glass_children();
		renderer.set_decoder(Rc::new(super::picture::decode_again));
		renderer.set_image_limit(IMAGE_BYTES);

		Ok(Self {
			#[cfg(feature = "native")]
			native: Default::default(),
			engine,
			requests,
			renderer,
			moving: None,
			base: None,
			top: None,
			children: HashMap::new(),
			stale: true,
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

		let ready = self.requests.take();

		#[cfg(any(feature = "notifications", feature = "native"))]
		let mut ready = ready;

		#[cfg(feature = "notifications")]
		if !active {
			self.requests.borrow_mut().notification = ready.notification.take_if(|item| {
				use ruvo_platform::NotificationAction::*;

				// 照会、取り消し、バッジだけを保留し、画面の更新はそのまま届ける。
				matches!(item.action, Query | Cancel(_) | Badge(_))
			});
		}

		#[cfg(not(feature = "notifications"))]
		let _ = active;

		#[cfg(feature = "native")]
		{
			ready.native = Rc::downgrade(&self.native);

			for (overlay, _) in ready.overlays.iter_mut().flatten() {
				attach_icons(&mut self.renderer, &mut overlay.content);
			}
		}

		ready
	}

	/// 別のスレッドで展開した結果を受け取る。待つ間に解放された画像は捨てる。
	pub fn image_decoded(&mut self, id: ImageId, result: Result<Picture, String>) {
		let decoding = &mut self.engine.platform_mut().decoding;
		let file = decoding.file(id);
		let users = decoding.finish(id);

		self.requests
			.borrow_mut()
			.images
			.push_shared(users, result, file);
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

	/// 画面を描く。写しの作成とレイヤーへの反映は、借用が解けてから画面側で行う。
	pub(super) fn draw(&mut self) -> Option<Frame> {
		let traced = super::trace::enabled().then(super::trace::now);

		self.engine.enable_scroll_layer();
		self.engine.frame_for_display()?;

		let engine_ms = traced.map(super::trace::millis);

		// 途中で失敗して戻ったときは、次の描画で全部を描き直す。
		let stale = std::mem::replace(&mut self.stale, true);
		let changed = self.engine.take_repaint() || stale;
		let scene = self.engine.last_frame();
		let front = self.engine.front();
		// 動きのない画面でも、前と同じ命令ならレイヤー上の画素をそのまま使う。
		let redraws = match front {
			Some(_) => stale || self.base.as_ref() != Some(scene),
			None => changed,
		};
		let painted = traced.map(|_| super::trace::now());
		let image = if redraws {
			self.renderer.set_scroll_layer(self.engine.scroll_layer());

			let Some(image) = surface::image(&mut self.renderer, scene) else {
				let (width, height) = CpuRenderer::dimensions(scene);

				eprintln!("[error] {}", msg!("screen.show_size", width, height));
				return None;
			};

			Some(image)
		} else {
			None
		};
		let base_ms = painted.map(super::trace::millis);
		let moving_started = traced.map(|_| super::trace::now());
		// 描き直す前に比べて、手前の面の画素を作り直すかを記録する。
		let front_redraws = traced.is_some()
			&& front.is_some_and(|front| self.moving.as_ref() != Some(&front.scene));
		let moving = match front {
			Some(front) => Some(Prepared::new(&mut self.renderer, &mut self.moving, front)?),
			None => {
				self.moving = None;
				None
			}
		};

		if image.is_some() {
			self.base = front.map(|_| scene.clone());
		}

		self.stale = false;

		if let (Some(engine_ms), Some(base_ms), Some(moving_started)) =
			(engine_ms, base_ms, moving_started)
		{
			super::trace::log(format_args!(
				"draw engine={engine_ms:.2}ms base={base_ms:.2}ms base_redraw={redraws} \
				 front={:.2}ms front_redraw={front_redraws} offset={:?} commands={} \
				 front_commands={} note={:?}",
				super::trace::millis(moving_started),
				front.map(|front| (front.offset.x, front.offset.y)),
				scene.commands.len(),
				front.map_or(0, |front| front.scene.commands.len()),
				self.engine.front_note(),
			));
		}

		Some(Frame {
			transition: self.engine.take_transition(),
			image,
			moving,
			top: self.glass_top(changed),
			children: self.glass_images(stale),
			nodes: (!self.engine.defer_semantics()).then(|| {
				let started = super::trace::enabled().then(super::trace::now);
				let nodes = self.engine.semantics();

				if let Some(started) = started {
					super::trace::log(format_args!(
						"semantics {:.2}ms nodes={}",
						super::trace::millis(started),
						nodes.len()
					));
				}

				nodes
			}),
		})
	}

	/// メニューの `preview` を画像にする。大きさは論理ピクセル。指定がなければ `None`。
	pub fn menu_preview(&mut self, id: NodeId) -> Option<(CFRetained<CGImage>, Size, f32)> {
		let scene = self.engine.context_menu_preview(id)?;
		let image = surface::image(&mut self.renderer, &scene)?;

		Some((image, scene.size, scene.scale))
	}

	/// UIKit に預けた画像はそのまま残る。スクロールだけで固定ボタンの画像を作り直さない。
	fn glass_images(&mut self, stale: bool) -> GlassUpdates {
		let mut updates = Vec::new();
		let children = self.engine.glass_children();

		for (id, scene) in children {
			if let Some((last, seen)) = self.children.get_mut(id) {
				*seen = true;

				if !stale && last == scene {
					continue;
				}
			}

			let image = surface::image(&mut self.renderer, scene);

			if image.is_some() {
				self.children.insert(*id, (scene.clone(), true));
			} else {
				self.stale = true;
			}

			updates.push((*id, image));
		}

		// 今回も表示した印を消しながら、消えたガラスだけを外す。
		self.children.retain(|id, (_, seen)| {
			let keep = std::mem::take(seen);

			if !keep {
				updates.push((*id, None));
			}

			keep
		});

		updates
	}

	/// OS のガラスより手前の面を描く。前のままでよければ None、ガラスがなければ中の値が None。
	/// `changed` は、画素の変わりうる更新があったか。
	fn glass_top(&mut self, changed: bool) -> Option<Option<CFRetained<CGImage>>> {
		if !changed {
			return None;
		}

		let moving = self.engine.front().is_some();
		let Some(top) = self.engine.glass_layer() else {
			self.top = None;
			return Some(None);
		};

		if moving && self.top.as_ref() == Some(top) {
			return None;
		}

		let image = surface::image(&mut self.renderer, top);

		// 面を作れなかったときは命令を覚えず、次の描画で同じ内容でも作り直す。
		self.stale |= image.is_none();
		self.top = (moving && image.is_some()).then(|| top.clone());
		Some(image)
	}

	/// 次の描画で、必ず全部の面を描き直す。
	pub(super) fn forget_drawn(&mut self) {
		self.stale = true;
		self.base = None;
		self.top = None;
		self.moving = None;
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
		surface::trim();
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
