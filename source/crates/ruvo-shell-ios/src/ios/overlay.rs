//! 動画の再生、OS とアプリの UI 部品、OS のガラスを、描画面の上の要素の位置に重ねる。
//!
//! 重ねる順は、下から OS のガラス、ガラスより手前を描いた面、動画とアプリの部品。
//!
//! 要素ごとに、見える範囲で切り抜くビューを置き、その中に AVPlayerLayer か部品のビューを要素の枠で
//! 置く。動画のビューは触れても入力を受けず、下の描画面に渡す。部品のビューは操作を受ける。

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_ui_kit::{UITextField, UIView};
use ruvo_platform::{Color, ControlEvent, NodeId, Overlay, OverlayContent, Rect};
use ruvo_render_apple as surface;
use ruvo_shell_ios::overlay::{clip_shadow, under_content};

use super::control::{SystemControl, TouchGuard};
use super::controller::RootController;
use super::platform::OverlayLayer;

/// 表示している中身。
enum Content {
	Glass {
		view: Retained<UIView>,
		/// OS が押下時に変形する contentView に直接載せる、入力を受けない画像。
		image: Option<Retained<UIView>>,
		/// 最後に設定した種類、色、角の丸み、反応の有無。同じなら設定し直さない。
		look: Option<(bool, Option<Color>, f32, bool)>,
		/// つなげるまとまり。
		container: Option<NodeId>,
	},
	#[cfg(feature = "video")]
	Video(Retained<objc2_quartz_core::CALayer>),
	#[cfg(feature = "native")]
	Native {
		/// 部品本体。破棄すると Swift 側も解放する。
		handle: ruvo_native_apple::ViewHandle,
		/// 最後に渡した値。同じなら渡し直さない。
		data: String,
		view: Option<Retained<UIView>>,
	},
	Control(Box<SystemControl>),
}

/// 表示している一組。
struct Shown {
	clip: Retained<UIView>,
	content: Content,
	/// ガラスと同じ下の段に置いているか。
	under: bool,
}

/// 一覧から外したが、入力中なのでまだ画面に残している表示。
pub struct Leaving(Vec<Shown>);

/// 要素ごとの表示。
#[derive(Default)]
pub struct OverlayViews {
	shown: HashMap<NodeId, Shown>,
	/// ガラスより手前を描いた面。
	top: Option<Retained<UIView>>,
	/// 近いガラスをつなげる面と、つなげる距離。
	containers: HashMap<NodeId, (Retained<UIView>, f32)>,
}

impl OverlayViews {
	/// 画面の一番下に並ぶ、ガラスの面と、手前の面より下に置くタブバーの数。
	fn glass_layers(&self) -> usize {
		let alone = |shown: &&Shown| {
			shown.under
				|| matches!(
					shown.content,
					Content::Glass {
						container: None,
						..
					}
				)
		};

		self.shown.values().filter(alone).count() + self.containers.len()
	}

	/// 操作を知らせてきた部品の要素と、`read` ならその値を返す。
	pub fn find_control(
		&self,
		sender: &AnyObject,
		read: bool,
	) -> Option<(NodeId, Option<ControlEvent>)> {
		self.shown
			.iter()
			.find_map(|(node, shown)| match &shown.content {
				Content::Control(control) if control.is(sender) => {
					Some((*node, read.then(|| control.moved()).flatten()))
				}
				_ => None,
			})
	}

	/// キーボードの入力を受けている部品の欄を返す。
	pub fn active_field(&self) -> Option<Retained<UITextField>> {
		self.shown.values().find_map(Shown::active_field)
	}
}

impl Shown {
	/// この要素の値を、作り直さずに見せられるか。操作部品は、種類と見せ方が同じときだけ使い回す。
	fn fits(&self, overlay: &Overlay) -> bool {
		match (&self.content, &overlay.content) {
			(Content::Control(view), OverlayContent::Control(control)) => view.fits(control),
			(Content::Control(_), _) | (_, OverlayContent::Control(_)) => false,
			_ => true,
		}
	}

	/// 入力を受けている欄。
	fn active_field(&self) -> Option<Retained<UITextField>> {
		match &self.content {
			Content::Control(view) => view.active_field(),
			_ => None,
		}
	}
}

/// 論理ピクセルの四角形を UIKit の四角形にする。
fn cg_rect(rect: Rect) -> CGRect {
	CGRect::new(
		CGPoint::new(f64::from(rect.x), f64::from(rect.y)),
		CGSize::new(f64::from(rect.width), f64::from(rect.height)),
	)
}

/// 切り抜くだけのビューを作る。`interactive` は、中の部品が操作を受けるか。
fn clip_view(mtm: MainThreadMarker, interactive: bool) -> Retained<UIView> {
	let view = UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO);

	view.setClipsToBounds(true);
	view.setUserInteractionEnabled(interactive);
	view
}

impl RootController {
	/// 一覧に合わせて表示を作り、動かし、外す。Engine の処理が終わってから呼ぶ。
	pub(super) fn apply_overlays(&self, list: super::platform::OverlayList) -> Leaving {
		let parent = self.text_view();
		let mut views = self.ivars().overlays.borrow_mut();
		let mut next = HashMap::new();
		let mut left = Vec::new();

		// 後に描く要素の表示ほど手前にする。先にあった表示の後から作った表示が、手前に残らないように。
		let mut previous: Option<Retained<UIView>> = None;

		for (overlay, layer) in list {
			let mut old = views.shown.remove(&overlay.node);

			left.extend(old.take_if(|shown| !shown.fits(&overlay)));

			let Some(mut shown) = old.or_else(|| create(self, &overlay, &layer)) else {
				continue;
			};
			let under = under_content(&overlay.content);

			if let OverlayContent::Glass {
				container: wanted,
				interactive,
				..
			} = overlay.content
			{
				let grouped = wanted.and_then(|(node, spacing)| {
					let content = container_content(self, &mut views.containers, node, spacing)?;

					Some((node, content, interactive))
				});
				let target: &UIView = match &grouped {
					Some((_, content, _)) => content,
					None => parent,
				};

				if (shown.clip.superview()).is_none_or(|current| !std::ptr::eq(&*current, target)) {
					target.insertSubview_atIndex(&shown.clip, 0);
				}

				if let Content::Glass { container, .. } = &mut shown.content {
					*container = grouped.map(|(node, ..)| node);
				}
			} else if under {
				if !shown.under || shown.clip.superview().is_none() {
					parent.insertSubview_atIndex(&shown.clip, 0);
				}
			} else if shown.under || shown.clip.superview().is_none() {
				parent.addSubview(&shown.clip);
			}

			shown.under = under;

			if !under && !matches!(shown.content, Content::Glass { .. }) {
				if let Some(below) = &previous {
					parent.insertSubview_aboveSubview(&shown.clip, below);
				}

				previous = Some(shown.clip.clone());
			}

			update(&mut shown, &overlay, &layer);
			place(&shown, &overlay);
			next.insert(overlay.node, shown);
		}

		left.extend(views.shown.drain().map(|(_, shown)| shown));
		views.shown = next;

		// 入力中の欄を外すと、キーボードの知らせが Engine に届く。ほかの依頼を反映した後に回す。
		let (typing, left): (Vec<_>, Vec<_>) = left
			.into_iter()
			.partition(|shown| shown.active_field().is_some());

		for shown in left {
			remove(shown);
		}

		arrange_containers(&mut views);

		if let Some(top) = &views.top {
			parent.insertSubview_atIndex(top, views.glass_layers() as isize);
		}

		Leaving(typing)
	}

	/// 外した表示と、見えないか使えなくなった部品の入力をやめる。
	///
	/// キーボードが閉じる知らせは、この中で Engine に届く。部品の一覧も依頼も借りていない間に呼ぶ。
	pub(super) fn leave_overlays(&self, leaving: Option<Leaving>) {
		if !self.ivars().typing.get() && leaving.as_ref().is_none_or(|left| left.0.is_empty()) {
			return;
		}

		let left = leaving.map_or_else(Vec::new, |leaving| leaving.0);
		let idle = {
			let views = self.ivars().overlays.borrow();
			let is_idle =
				|shown: &&Shown| shown.clip.isHidden() || !shown.clip.isUserInteractionEnabled();

			views
				.shown
				.values()
				.filter(is_idle)
				.find_map(Shown::active_field)
		};

		for field in left.iter().filter_map(Shown::active_field).chain(idle) {
			self.stop_typing(&field);
		}

		for shown in left {
			remove(shown);
		}
	}

	/// 個々のガラスの文字や絵を、そのガラスの変形と一緒に動かす。
	pub(super) fn show_glass_children(&self, updates: super::host::GlassUpdates) {
		if updates.is_empty() {
			return;
		}

		let mut views = self.ivars().overlays.borrow_mut();

		for (id, next) in updates {
			let Some(Shown {
				content: Content::Glass { view, image, .. },
				..
			}) = views.shown.get_mut(&id)
			else {
				continue;
			};
			let Some(next) = next else {
				if let Some(old) = image.take() {
					old.removeFromSuperview();
				}

				continue;
			};
			// SAFETY: view はメインスレッドで保持する UIVisualEffectView。子の UIView を
			// 呼び出し中だけ保持し、追加した画像のビューは contentView と Shown が保持する。
			let content: Retained<UIView> = unsafe { msg_send![&**view, contentView] };
			let picture = image.get_or_insert_with(|| clip_view(self.mtm(), false));

			if picture.superview().is_none_or(|parent| parent != content) {
				content.addSubview(picture);
			}

			picture.setFrame(view.bounds());
			surface::present(&picture.layer(), &next);
		}
	}

	/// ガラスより手前の面を差し替える。`image` が None なら外す。
	pub(super) fn show_glass_top(&self, image: Option<CFRetained<CGImage>>) {
		let mtm = self.mtm();
		let parent = self.text_view();
		let mut views = self.ivars().overlays.borrow_mut();
		let Some(image) = image else {
			if let Some(top) = views.top.take() {
				top.removeFromSuperview();
			}

			return;
		};
		let glasses = views.glass_layers();
		let top = views.top.get_or_insert_with(|| {
			let top = clip_view(mtm, false);

			parent.insertSubview_atIndex(&top, glasses as isize);
			top
		});

		top.setFrame(parent.bounds());
		surface::present(&top.layer(), &image);
	}
}

/// まとまりの面を用意して、ガラスを置くビューを返す。iOS 26 より前なら None。
fn container_content(
	owner: &RootController,
	containers: &mut HashMap<NodeId, (Retained<UIView>, f32)>,
	node: NodeId,
	spacing: f32,
) -> Option<Retained<UIView>> {
	let class = AnyClass::get(c"UIGlassContainerEffect")?;
	let parent = owner.text_view();

	if containers
		.get(&node)
		.is_none_or(|(_, current)| *current != spacing)
	{
		// SAFETY: iOS 26 の公開されたクラスで、引数のない new で作れる。
		let effect: Option<Retained<AnyObject>> = unsafe { msg_send![class, new] };
		let effect = effect?;
		// SAFETY: UIGlassContainerEffect の spacing は CGFloat を受け取る。
		let _: () = unsafe { msg_send![&effect, setSpacing: f64::from(spacing)] };

		if let Entry::Vacant(entry) = containers.entry(node) {
			let view = glass_view()?;

			parent.insertSubview_atIndex(&view, 0);
			entry.insert((view, spacing));
		}

		let (view, current) = containers.get_mut(&node)?;

		// SAFETY: view は UIVisualEffectView で、setEffect: は UIVisualEffect を受け取る。
		let _: () = unsafe { msg_send![&**view, setEffect: &*effect] };
		*current = spacing;
	}

	let (view, _) = containers.get(&node)?;

	view.setFrame(parent.bounds());
	// SAFETY: view は UIVisualEffectView で、contentView はその子の UIView を返す。
	unsafe { msg_send![&**view, contentView] }
}

/// 中のガラスがなくなった面を外し、反応するガラスがある面だけを触れられるようにする。
fn arrange_containers(views: &mut OverlayViews) {
	let OverlayViews {
		shown, containers, ..
	} = views;

	containers.retain(|node, (view, _)| {
		let mut members = shown.values().filter(
			|shown| matches!(shown.content, Content::Glass { container: Some(it), .. } if it == *node),
		);
		let Some(first) = members.next() else {
			view.removeFromSuperview();
			return false;
		};
		let interactive = std::iter::once(first)
			.chain(members)
			.any(|shown| shown.clip.isUserInteractionEnabled());

		view.setUserInteractionEnabled(interactive);
		true
	});
}

/// 色を UIColor にする。
fn ui_color(color: Color) -> Option<Retained<AnyObject>> {
	let class = AnyClass::get(c"UIColor")?;

	// SAFETY: UIColor の公開されたクラスメソッドで、4つの値はどれも CGFloat。
	unsafe {
		msg_send![
			class,
			colorWithRed: f64::from(color.r),
			green: f64::from(color.g),
			blue: f64::from(color.b),
			alpha: f64::from(color.a),
		]
	}
}

/// ガラスの効果を作る。iOS 26 より前なら None。
fn glass_effect(
	clear: bool,
	tint: Option<Color>,
	interactive: bool,
) -> Option<Retained<AnyObject>> {
	let class = AnyClass::get(c"UIGlassEffect")?;
	// UIGlassEffectStyle の Regular は 0、Clear は 1。
	let style: isize = isize::from(clear);
	// SAFETY: iOS 26 の公開されたクラスメソッドで、引数は NSInteger。
	let effect: Option<Retained<AnyObject>> = unsafe { msg_send![class, effectWithStyle: style] };
	let effect = effect?;

	if let Some(color) = tint.and_then(ui_color) {
		// SAFETY: UIGlassEffect の tintColor は UIColor を受け取る。
		let _: () = unsafe { msg_send![&effect, setTintColor: &*color] };
	}

	if interactive {
		// SAFETY: UIGlassEffect の interactive は BOOL を受け取る。
		let _: () = unsafe { msg_send![&effect, setInteractive: true] };
	}

	Some(effect)
}

/// ガラスの種類、色、角の丸み、反応の有無を反映する。
fn style_glass(view: &UIView, clear: bool, tint: Option<Color>, radius: f32, interactive: bool) {
	// OS の反応は、ガラスのビューが触れられたときだけ起きる。触れた指は応答の順に画面まで届く。
	view.setUserInteractionEnabled(interactive);

	// SAFETY: view は UIVisualEffectView で、contentView はその子の UIView を返す。
	let content: Option<Retained<UIView>> = unsafe { msg_send![view, contentView] };

	if let Some(content) = content {
		content.setMultipleTouchEnabled(true);
	}

	let Some(effect) = glass_effect(clear, tint, interactive) else {
		return;
	};

	// SAFETY: view は UIVisualEffectView で、setEffect: は UIVisualEffect を受け取る。
	let _: () = unsafe { msg_send![view, setEffect: &*effect] };
	let radius = f64::from(radius);
	let corners = AnyClass::get(c"UICornerRadius").zip(AnyClass::get(c"UICornerConfiguration"));

	if let Some((corner, configuration)) = corners
		&& corner.class_method(sel!(fixedRadius:)).is_some()
		&& configuration
			.class_method(sel!(configurationWithUniformRadius:))
			.is_some()
	{
		// SAFETY: 上で確かめた iOS 26 のクラスメソッドで、引数の型は宣言に合わせている。
		let value: Option<Retained<AnyObject>> = unsafe { msg_send![corner, fixedRadius: radius] };

		if let Some(value) = value {
			// SAFETY: 上と同じ。UICornerRadius を1つ受け取る。
			let made: Option<Retained<AnyObject>> =
				unsafe { msg_send![configuration, configurationWithUniformRadius: &*value] };

			if let Some(made) = made {
				// SAFETY: UIView の cornerConfiguration は UICornerConfiguration を受け取る。
				let _: () = unsafe { msg_send![view, setCornerConfiguration: &*made] };
			}
		}
	}
}

/// OS のガラスのビューを作る。
fn glass_view() -> Option<Retained<UIView>> {
	let class = AnyClass::get(c"UIVisualEffectView")?;
	// SAFETY: UIVisualEffectView は UIView の子で、効果なしの指定 (nil) で作れる。
	let view: Option<Retained<UIView>> = unsafe {
		let allocated: objc2::rc::Allocated<UIView> = msg_send![class, alloc];

		msg_send![allocated, initWithEffect: std::ptr::null::<AnyObject>()]
	};

	view.inspect(|view| view.setUserInteractionEnabled(false))
}

/// 新しい表示を作る。部品を組み込んでいなければ None。
fn create(owner: &RootController, overlay: &Overlay, layer: &OverlayLayer) -> Option<Shown> {
	let mtm = owner.mtm();

	match &overlay.content {
		OverlayContent::Glass { .. } => {
			let clip = clip_view(mtm, false);
			let view = glass_view()?;

			clip.addSubview(&view);
			Some(Shown {
				clip,
				content: Content::Glass {
					view,
					image: None,
					look: None,
					container: None,
				},
				under: false,
			})
		}
		OverlayContent::Video { .. } => {
			#[cfg(feature = "video")]
			{
				let layer = layer.clone()?;
				let clip = clip_view(mtm, false);

				clip.layer().addSublayer(&layer);
				Some(Shown {
					clip,
					content: Content::Video(layer),
					under: false,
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
					// 絵柄は操作を受けず、下のボタンに通す。
					clip: clip_view(mtm, module != "symbol"),
					content: Content::Native {
						handle: ruvo_native_apple::ViewHandle::create(module)?,
						data: String::new(),
						view: None,
					},
					under: false,
				})
			}
			#[cfg(not(feature = "native"))]
			{
				let _ = module;
				None
			}
		}
		OverlayContent::Control(control) => {
			let view = SystemControl::create(owner, control)?;
			let clip = TouchGuard::new(mtm, control.kind).into_super();

			clip.setClipsToBounds(true);
			clip.setUserInteractionEnabled(false);
			clip.addSubview(view.view());
			Some(Shown {
				clip,
				content: Content::Control(Box::new(view)),
				under: false,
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
				interactive,
				..
			} = overlay.content
			else {
				return;
			};
			let latest = Some((clear, tint, radius, interactive));

			shown
				.clip
				.setUserInteractionEnabled(interactive && !overlay.blocked);

			if *look != latest {
				style_glass(view, clear, tint, radius, interactive);
				*look = latest;
			}
		}
		#[cfg(feature = "video")]
		Content::Video(current) => {
			if let Some(layer) = layer
				&& (current != layer || layer.superlayer().is_none())
			{
				current.removeFromSuperlayer();
				shown.clip.layer().addSublayer(layer);
				*current = layer.clone();
			}
		}
		#[cfg(feature = "native")]
		Content::Native { handle, data, view } => {
			let _ = layer;
			let OverlayContent::Native {
				module,
				data: latest,
				..
			} = &overlay.content
			else {
				return;
			};

			// モーダルを閉じたときは、部品のデータが同じでも操作を戻す。
			shown
				.clip
				.setUserInteractionEnabled(module != "symbol" && !overlay.blocked);

			if data == latest {
				return;
			}

			data.clone_from(latest);

			let Some(pointer) = handle.update(latest) else {
				return;
			};
			// SAFETY: Swift は部品が持ち続ける UIView を返す。ここで参照を一つ増やして保持する。
			let next = unsafe { Retained::retain(pointer.cast::<UIView>()) };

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
			let OverlayContent::Control(control) = &overlay.content else {
				return;
			};

			view.update(control);
			// 使えない間と、値を見せるだけの部品は、触れても下の描画面に渡す。
			shown.clip.setUserInteractionEnabled(
				view.is_interactive() && !control.disabled && !overlay.blocked,
			);
		}
	}
}

/// 画面から外す。
fn remove(shown: Shown) {
	#[cfg(feature = "video")]
	if let Content::Video(layer) = &shown.content {
		layer.removeFromSuperlayer();
	}

	shown.clip.removeFromSuperview();
}

/// 切り抜きのビューを見える範囲に、中身を要素の枠に置く。
fn place(shown: &Shown, overlay: &Overlay) {
	let clip = overlay.clip;
	let frame = overlay.frame;
	let inside = Rect::new(
		frame.x - clip.x,
		frame.y - clip.y,
		frame.width,
		frame.height,
	);

	// 枠の外の効果を許しても、操作を受ける範囲は広げない。
	if let Some(clips) = clip_shadow(overlay) {
		shown.clip.setClipsToBounds(clips);
	}

	shown.clip.setHidden(!overlay.visible);
	// SAFETY: メインスレッドで Shown が保持する UIView に真偽値だけを渡す。
	let _: () = unsafe { msg_send![&*shown.clip, setAccessibilityElementsHidden: overlay.blocked] };
	// 動いている画面の中の表示は手前の面の上に、ほかの表示はその下に置く。
	shown.clip.layer().setZPosition(match overlay.lifted {
		true => super::moving::FRONT_Z + 1.0,
		false => 0.0,
	});
	shown.clip.setFrame(cg_rect(clip));

	match &shown.content {
		Content::Glass { view, .. } => view.setFrame(cg_rect(inside)),
		#[cfg(feature = "video")]
		Content::Video(layer) => {
			// 位置を変えるたびに動きが付かないよう、暗黙のアニメーションを止める。
			objc2_quartz_core::CATransaction::begin();
			objc2_quartz_core::CATransaction::setDisableActions(true);
			layer.setFrame(cg_rect(inside));
			objc2_quartz_core::CATransaction::commit();
		}
		#[cfg(feature = "native")]
		Content::Native { view, .. } => {
			if let Some(view) = view {
				view.setFrame(cg_rect(inside));
			}
		}
		Content::Control(view) => view.place(cg_rect(inside)),
	}
}
