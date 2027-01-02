//! 動画の再生、OS とアプリの UI 部品、OS のガラスを、描画面の上の要素の位置に重ねる。
//!
//! 重ねる順は、下から OS のガラス、ガラスより手前を描いた面、動画とアプリの部品。
//!
//! 要素ごとに、見える範囲で切り抜くビューを置き、その中に AVPlayerLayer か部品のビューを要素の枠で
//! 置く。動画のビューはマウスの操作を受けず、親の HostView に渡る。部品のビューは操作を受ける。

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{NSColor, NSView, NSWindowOrderingMode};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use ruvo_platform::{Color, ControlEvent, NodeId, Overlay, OverlayContent, Rect};

use super::control::{Cause, SystemControl, ns_color};
use super::platform::OverlayLayer;
use super::surface;
use super::view::HostView;

/// 表示している中身。
enum Content {
	Glass {
		view: Retained<NSView>,
		/// 最後に設定した種類、色、角の丸み。同じなら設定し直さない。
		look: Option<(bool, Option<Color>, f32)>,
		/// つなげるまとまり。
		container: Option<NodeId>,
	},
	#[cfg(feature = "video")]
	Video {
		view: Retained<NSView>,
		layer: Retained<objc2_quartz_core::CALayer>,
	},
	#[cfg(feature = "native")]
	Native {
		/// 部品本体。破棄すると Swift 側も解放する。
		handle: ruvo_native_apple::ViewHandle,
		/// 最後に渡した値。同じなら渡し直さない。
		data: String,
		view: Option<Retained<NSView>>,
	},
	Control(Box<SystemControl>),
}

/// 表示している一組。
struct Shown {
	clip: Retained<NSView>,
	content: Content,
}

/// 要素ごとの表示。
#[derive(Default)]
pub struct OverlayViews {
	shown: HashMap<NodeId, Shown>,
	/// ガラスより手前を描いた面。
	top: Option<Retained<NSView>>,
	/// 近いガラスをつなげる面と、つなげる距離。
	containers: HashMap<NodeId, (Retained<NSView>, f32)>,
}

impl OverlayViews {
	/// 操作を知らせてきた部品の要素と、その操作を返す。
	pub(super) fn find_control(
		&self,
		sender: &AnyObject,
		cause: Cause,
		mtm: MainThreadMarker,
	) -> Option<(NodeId, Vec<ControlEvent>)> {
		self.shown
			.iter()
			.find_map(|(node, shown)| match &shown.content {
				Content::Control(control) if control.is(sender) => {
					Some((*node, control.moved(cause, mtm)))
				}
				_ => None,
			})
	}
}

/// 論理ピクセルの四角形を AppKit の四角形にする。
fn ns_rect(rect: Rect) -> NSRect {
	NSRect::new(
		NSPoint::new(f64::from(rect.x), f64::from(rect.y)),
		NSSize::new(f64::from(rect.width), f64::from(rect.height)),
	)
}

/// 中身を持たないビューを作る。
fn plain_view(mtm: MainThreadMarker) -> Retained<NSView> {
	NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO)
}

/// 切り抜くだけのビューを作る。
fn clip_view(mtm: MainThreadMarker) -> Retained<NSView> {
	let clip = plain_view(mtm);

	clip.setWantsLayer(true);

	if let Some(layer) = clip.layer() {
		layer.setMasksToBounds(true);
	}

	clip
}

/// OS のガラスのビューを作る。macOS 26 より前なら None。
fn glass_view() -> Option<Retained<NSView>> {
	let class = AnyClass::get(c"NSGlassEffectView")?;

	// SAFETY: NSGlassEffectView は NSView の子で、引数のない new で作れる。
	unsafe { msg_send![class, new] }
}

/// ガラスの種類、色、角の丸みを反映する。
fn style_glass(view: &NSView, clear: bool, tint: Option<Color>, radius: f32) {
	let tint: Option<Retained<NSColor>> = ns_color(tint);

	// SAFETY: view は glass_view が作った NSGlassEffectView で、公開されたプロパティの型に合わせている。
	// NSGlassEffectViewStyle の Regular は 0、Clear は 1。
	unsafe {
		let _: () = msg_send![view, setStyle: isize::from(clear)];
		let _: () = msg_send![view, setTintColor: tint.as_deref()];
		let _: () = msg_send![view, setCornerRadius: f64::from(radius)];
	}
}

impl HostView {
	/// 一覧に合わせて表示を作り、動かし、外す。Engine の処理が終わってから呼ぶ。
	pub(super) fn apply_overlays(&self, list: super::platform::OverlayList) {
		let had_focus = self.focused_overlay().is_some();
		let mut views = self.ivars().overlays.borrow_mut();
		let mut next = HashMap::new();
		let mut gone = Vec::new();

		for (overlay, layer) in list {
			let mut old = views.shown.remove(&overlay.node);

			// 種類の変わった部品は作り直す。
			if let OverlayContent::Control(control) = &overlay.content {
				gone.extend(old.take_if(
					|shown| matches!(&shown.content, Content::Control(view) if view.is_other(control)),
				));
			}

			let Some(mut shown) = old.or_else(|| create(self, &overlay, &layer)) else {
				continue;
			};

			if let OverlayContent::Glass {
				container: wanted, ..
			} = overlay.content
			{
				let grouped = wanted.and_then(|(node, spacing)| {
					let content = container_content(self, &mut views.containers, node, spacing)?;

					Some((node, content))
				});
				let target: &NSView = match &grouped {
					Some((_, content)) => content,
					None => self,
				};

				// SAFETY: メインスレッドで、親を読むだけである。
				let current = unsafe { shown.clip.superview() };

				if current.is_none_or(|current| !std::ptr::eq(&*current, target)) {
					// ガラスは、手前の面とほかの表示の下に置く。
					target.addSubview_positioned_relativeTo(
						&shown.clip,
						NSWindowOrderingMode::Below,
						None,
					);
				}

				if let Content::Glass { container, .. } = &mut shown.content {
					*container = grouped.map(|(node, _)| node);
				}
			// SAFETY: メインスレッドで、親を読むだけである。
			} else if unsafe { shown.clip.superview() }.is_none() {
				self.addSubview(&shown.clip);
			}

			update(&mut shown, &overlay, &layer);
			place(&shown, &overlay);
			next.insert(overlay.node, shown);
		}

		gone.extend(views.shown.drain().map(|(_, shown)| shown));
		views.shown = next;

		// 中のガラスがなくなった面を外す。
		let OverlayViews {
			shown, containers, ..
		} = &mut *views;

		containers.retain(|node, (view, _)| {
			let used = shown.values().any(
				|shown| matches!(shown.content, Content::Glass { container: Some(it), .. } if it == *node),
			);

			if !used {
				view.removeFromSuperview();
			}

			used
		});
		drop(views);

		// 入力中の部品を外すと AppKit が知らせてくるので、一覧の借用を終えてから外す。
		for shown in gone {
			remove(shown);
		}

		// 入力中の部品が消えたら、キーボードの入力先を画面に戻す。
		if had_focus && self.focused_overlay().is_none() {
			self.take_typing();
		}
	}

	/// キーボードの入力先を画面に戻す。
	pub(super) fn take_typing(&self) {
		if let Some(window) = self.window() {
			window.makeFirstResponder(Some(self));
		}
	}

	/// キーボードの入力を受けている、重ねた部品のビュー。文字の欄では、編集用の子が受けている。
	fn focused_overlay(&self) -> Option<Retained<NSView>> {
		self.window()?
			.firstResponder()?
			.downcast::<NSView>()
			.ok()
			.filter(|view| {
				!std::ptr::addr_eq(&raw const **view, &raw const *self) && view.isDescendantOf(self)
			})
	}

	/// 入力を受ける操作部品が変わっていたら、Engine に伝える。Engine の処理の外で呼ぶ。
	pub(super) fn check_typing(&self) {
		let before = self.ivars().typing_control.get();
		let now = self.focused_overlay().and_then(|view| {
			(self.ivars().overlays.try_borrow().ok()?)
				.shown
				.iter()
				.find(|(_, shown)| {
					matches!(shown.content, Content::Control(_)) && view.isDescendantOf(&shown.clip)
				})
				.map(|(node, _)| *node)
		});

		if before == now {
			return;
		}

		// 知らせた先でアプリが入力先を移すことがあるので、先に覚える。
		self.ivars().typing_control.set(now);
		self.drive(move |host| {
			if let Some(node) = before {
				host.engine.control_focus(node, false);
			}

			if let Some(node) = now {
				host.engine.control_focus(node, true);
			}
		});
	}

	/// ガラスより手前の面を差し替える。`image` が None なら外す。
	pub(super) fn show_glass_top(&self, image: Option<CFRetained<CGImage>>) {
		let mut views = self.ivars().overlays.borrow_mut();
		let Some(image) = image else {
			if let Some(top) = views.top.take() {
				top.removeFromSuperview();
			}

			return;
		};
		let OverlayViews {
			shown,
			top,
			containers,
		} = &mut *views;
		let top = top.get_or_insert_with(|| {
			let view = plain_view(self.mtm());

			view.setWantsLayer(true);
			view
		});
		let alone = shown
			.values()
			.filter(|shown| {
				matches!(
					shown.content,
					Content::Glass {
						container: None,
						..
					}
				)
			})
			.map(|shown| &shown.clip);
		let glasses = alone.chain(containers.values().map(|(view, _)| view));

		// どのガラスよりも上で、ほかの表示よりは下になる位置に置く。一度置けば順は変わらないので、
		// 後から足したガラスは一番下に入る。
		// SAFETY: メインスレッドで、親を読むだけである。
		if unsafe { top.superview() }.is_none() {
			self.addSubview_positioned_relativeTo(top, NSWindowOrderingMode::Below, None);

			for glass in glasses {
				self.addSubview_positioned_relativeTo(
					glass,
					NSWindowOrderingMode::Below,
					Some(top),
				);
			}
		}

		top.setFrame(self.bounds());

		if let Some(layer) = top.layer() {
			surface::present(&layer, &image);
		}
	}
}

ruvo_host_apple::guarded_class!(
	/// まとまりの中身。画面と同じく、左上を原点にする。
	// SAFETY: 上書きするメソッドは NSView の約束を守る。Drop はない。
	#[unsafe(super(NSView))]
	#[thread_kind = MainThreadOnly]
	struct FlippedView;

	impl FlippedView {
		#[unsafe(method(isFlipped))]
		fn is_flipped(&self) -> bool {
			true
		}
	}
);

/// まとまりの面を用意して、ガラスを置くビューを返す。macOS 26 より前なら None。
fn container_content(
	owner: &HostView,
	containers: &mut HashMap<NodeId, (Retained<NSView>, f32)>,
	node: NodeId,
	spacing: f32,
) -> Option<Retained<NSView>> {
	let class = AnyClass::get(c"NSGlassEffectContainerView")?;

	if let Entry::Vacant(entry) = containers.entry(node) {
		// SAFETY: NSGlassEffectContainerView は NSView の子で、引数のない new で作れる。
		let view: Option<Retained<NSView>> = unsafe { msg_send![class, new] };
		let view = view?;
		let content = FlippedView::alloc(owner.mtm()).set_ivars(());
		// SAFETY: NSView の initWithFrame: の型と一致する。
		let content: Retained<FlippedView> =
			unsafe { msg_send![super(content), initWithFrame: NSRect::ZERO] };

		// SAFETY: contentView は NSView を受け取る。
		let _: () = unsafe { msg_send![&view, setContentView: &**content] };
		owner.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
		entry.insert((view, f32::NAN));
	}

	let (view, current) = containers.get_mut(&node)?;

	if *current != spacing {
		// SAFETY: NSGlassEffectContainerView の spacing は CGFloat を受け取る。
		let _: () = unsafe { msg_send![&**view, setSpacing: f64::from(spacing)] };
		*current = spacing;
	}

	view.setFrame(owner.bounds());

	// SAFETY: contentView は上で設定した NSView を返す。
	let content: Option<Retained<NSView>> = unsafe { msg_send![&**view, contentView] };

	if let Some(content) = &content {
		content.setFrame(owner.bounds());
	}

	content
}

/// 新しい表示を作る。部品を組み込んでいなければ None。
fn create(owner: &HostView, overlay: &Overlay, layer: &OverlayLayer) -> Option<Shown> {
	let mtm = owner.mtm();

	match &overlay.content {
		OverlayContent::Glass { .. } => {
			let clip = clip_view(mtm);
			let view = glass_view()?;

			clip.addSubview(&view);
			Some(Shown {
				clip,
				content: Content::Glass {
					view,
					look: None,
					container: None,
				},
			})
		}
		OverlayContent::Video { .. } => {
			#[cfg(feature = "video")]
			{
				let layer = layer.clone()?;
				let clip = clip_view(mtm);

				let view = plain_view(mtm);

				// レイヤーを先に渡すと、ビューは中身を描かずにレイヤーを見せるだけになる。
				view.setLayer(Some(&layer));
				view.setWantsLayer(true);
				clip.addSubview(&view);
				Some(Shown {
					clip,
					content: Content::Video { view, layer },
				})
			}
			#[cfg(not(feature = "video"))]
			{
				let _ = layer;
				None
			}
		}
		OverlayContent::Native { module, .. } => {
			#[cfg(feature = "native")]
			{
				Some(Shown {
					clip: clip_view(mtm),
					content: Content::Native {
						handle: ruvo_native_apple::ViewHandle::create(module)?,
						data: String::new(),
						view: None,
					},
				})
			}
			#[cfg(not(feature = "native"))]
			{
				let _ = module;
				None
			}
		}
		OverlayContent::Control(control) => {
			let view = SystemControl::create(owner, control.kind, &control.variant)?;
			let clip = clip_view(mtm);

			clip.addSubview(view.view());
			Some(Shown {
				clip,
				content: Content::Control(Box::new(view)),
			})
		}
	}
}

/// 中身の変化を反映する。
fn update(shown: &mut Shown, overlay: &Overlay, layer: &OverlayLayer) {
	match &mut shown.content {
		Content::Glass { view, look, .. } => {
			let _ = layer;
			let OverlayContent::Glass {
				clear,
				tint,
				radius,
				..
			} = overlay.content
			else {
				return;
			};
			let latest = Some((clear, tint, radius));

			if *look != latest {
				style_glass(view, clear, tint, radius);
				*look = latest;
			}
		}
		#[cfg(feature = "video")]
		Content::Video {
			view,
			layer: current,
		} => {
			if let Some(layer) = layer
				&& (current != layer || view.layer().as_ref() != Some(layer))
			{
				view.setLayer(Some(layer));
				view.setWantsLayer(true);
				*current = layer.clone();
			}
		}
		#[cfg(feature = "native")]
		Content::Native { handle, data, view } => {
			let _ = layer;
			let OverlayContent::Native { data: latest, .. } = &overlay.content else {
				return;
			};

			if data == latest {
				return;
			}

			data.clone_from(latest);

			let Some(pointer) = handle.update(latest) else {
				return;
			};
			// SAFETY: Swift は部品が持ち続ける NSView を返す。ここで参照を一つ増やして保持する。
			let next = unsafe { Retained::retain(pointer.cast::<NSView>()) };

			if let Some(next) = next
				&& view.as_ref() != Some(&next)
			{
				if let Some(old) = view.take() {
					old.removeFromSuperview();
				}

				shown.clip.addSubview(&next);
				*view = Some(next);
			}
		}
		Content::Control(view) => {
			let _ = layer;

			if let OverlayContent::Control(control) = &overlay.content {
				view.update(control);
			}
		}
	}
}

/// 画面から外す。
fn remove(shown: Shown) {
	if let Content::Control(control) = &shown.content {
		control.close();
	}

	shown.clip.removeFromSuperview();
}

/// 切り抜きのビューを見える範囲に、中身を要素の枠に置く。
fn place(shown: &Shown, overlay: &Overlay) {
	let clip = overlay.clip;
	let frame = overlay.frame;
	// 切り抜きのビューは反転していないので、下からの位置で置く。
	let inside = Rect::new(
		frame.x - clip.x,
		clip.height - (frame.y - clip.y) - frame.height,
		frame.width,
		frame.height,
	);

	// ガラスは自分の影を枠の外に描く。全体が見えるときに切り抜くと、角に影が四角く残る。
	if matches!(shown.content, Content::Glass { .. })
		&& let Some(layer) = shown.clip.layer()
	{
		layer.setMasksToBounds(clip != frame);
	}

	shown.clip.setHidden(!overlay.visible);
	shown.clip.setFrame(ns_rect(clip));

	match &shown.content {
		Content::Glass { view, .. } => view.setFrame(ns_rect(inside)),
		#[cfg(feature = "video")]
		Content::Video { view, .. } => view.setFrame(ns_rect(inside)),
		#[cfg(feature = "native")]
		Content::Native { view, .. } => {
			if let Some(view) = view {
				view.setFrame(ns_rect(inside));
			}
		}
		Content::Control(view) => view.place(ns_rect(inside)),
	}
}
