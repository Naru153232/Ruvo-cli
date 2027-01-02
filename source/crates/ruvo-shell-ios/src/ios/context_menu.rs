//! ContextMenu の長押しで、OS のプレビュー付きメニューを開く。
//!
//! 主な機能
//! - 描画面に UIContextMenuInteraction を付け、押された位置のメニューを Engine に尋ねる
//! - 要素の枠を写したプレビューを浮かせる
//! - 開いたことと選んだ項目を Engine に伝える

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSCopying, NSObjectProtocol};
use objc2_ui_kit::{
	UIBezierPath, UIColor, UIContextMenuConfiguration, UIContextMenuInteraction,
	UIContextMenuInteractionAnimating, UIContextMenuInteractionCommitAnimating,
	UIContextMenuInteractionCommitStyle, UIContextMenuInteractionDelegate, UIEdgeInsets, UIImage,
	UIImageOrientation, UIImageView, UIMenuElement, UIPreviewParameters, UIPreviewTarget,
	UITargetedPreview, UIView, UIViewController,
};
use ruvo_platform::{NodeId, Point, Size};

use super::controller::RootController;
use super::menu;
use super::text_view::TextView;

/// CSS の四隅をプレビューの座標で描く。楕円の四分円は三次ベジェで近似する。
fn outline(size: CGSize, radii: [Size; 4]) -> Retained<UIBezierPath> {
	let path = UIBezierPath::new();
	let [tl, tr, br, bl] = radii.map(|r| (f64::from(r.width), f64::from(r.height)));
	let (w, h) = (size.width, size.height);
	let point = CGPoint::new;
	path.moveToPoint(point(tl.0, 0.0));
	for (start, corner, end) in [
		(point(w - tr.0, 0.0), point(w, 0.0), point(w, tr.1)),
		(point(w, h - br.1), point(w, h), point(w - br.0, h)),
		(point(bl.0, h), point(0.0, h), point(0.0, h - bl.1)),
		(point(0.0, tl.1), point(0.0, 0.0), point(tl.0, 0.0)),
	] {
		let control = |p: CGPoint| {
			point(
				p.x + (corner.x - p.x) * 0.5522847498,
				p.y + (corner.y - p.y) * 0.5522847498,
			)
		};
		path.addLineToPoint(start);
		path.addCurveToPoint_controlPoint1_controlPoint2(end, control(start), control(end));
	}
	path.closePath();
	path
}

/// メニューの受け手が持つ状態。
pub struct Ivars {
	controller: Weak<RootController>,
	view: Weak<TextView>,
	/// 開いているメニューの要素と、プレビューの枠。
	shown: Cell<Option<(NodeId, CGRect, [Size; 4])>>,
	/// 開いた時点でプレビューの押下を受け取る指定があったか。
	preview_press: Cell<bool>,
	/// 選んだ項目の番号。
	chosen: Cell<Option<usize>>,
	/// 前のメニューの終了通知で次のメニューを閉じないための番号。
	generation: Cell<u64>,
	/// 次の長押しが前の終了アニメーションを追い越したときに使う。
	ending: Cell<bool>,
	/// プレビューの確定時は、通常の終了通知より確定アニメーションの完了を優先する。
	committing: Cell<bool>,
}

ruvo_host_apple::guarded_class!(
	/// 長押しのメニューの受け手。
	// SAFETY: NSObject を継承する条件を満たす。Drop はない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	pub struct MenuDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for MenuDelegate {}

	// SAFETY: 引数と戻り値の型は UIKit の宣言に合わせた。
	unsafe impl UIContextMenuInteractionDelegate for MenuDelegate {
		/// 押された位置にメニューがあれば、その中身を返す。なければ OS は何もしない。
		#[unsafe(method_id(contextMenuInteraction:configurationForMenuAtLocation:))]
		fn configuration(
			&self,
			_interaction: &UIContextMenuInteraction,
			location: CGPoint,
		) -> Option<Retained<UIContextMenuConfiguration>> {
			self.configure(location)
		}

		/// iOS 16 以降の項目ごとの表示でも元の要素の形を使う。
		#[unsafe(method_id(contextMenuInteraction:configuration:highlightPreviewForItemWithIdentifier:))]
		fn highlight_item(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
			_identifier: &ProtocolObject<dyn NSCopying>,
		) -> Option<Retained<UITargetedPreview>> {
			self.preview()
		}

		/// 閉じるときも表示時と同じ輪郭に戻す。
		#[unsafe(method_id(contextMenuInteraction:configuration:dismissalPreviewForItemWithIdentifier:))]
		fn dismiss_item(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
			_identifier: &ProtocolObject<dyn NSCopying>,
		) -> Option<Retained<UITargetedPreview>> {
			self.preview()
		}

		/// 従来の表示通知でも同じプレビューを返す。
		#[unsafe(method_id(contextMenuInteraction:previewForHighlightingMenuWithConfiguration:))]
		fn highlight(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
		) -> Option<Retained<UITargetedPreview>> {
			self.preview()
		}

		/// 閉じるときは、元の要素の位置へ戻す。
		#[unsafe(method_id(contextMenuInteraction:previewForDismissingMenuWithConfiguration:))]
		fn dismissal(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
		) -> Option<Retained<UITargetedPreview>> {
			self.preview()
		}

		#[unsafe(method(contextMenuInteraction:willDisplayMenuForConfiguration:animator:))]
		fn will_display(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
			_animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
		) {
			let Some((node, ..)) = self.ivars().shown.get() else {
				return;
			};

			if let Some(controller) = self.ivars().controller.load() {
				controller.drive(move |host| host.engine.context_menu_opened(node));
			}
		}

		/// プレビューの押下を受け、UIKit が閉じ終えてからアプリに操作を返す。
		#[unsafe(method(contextMenuInteraction:willPerformPreviewActionForMenuWithConfiguration:animator:))]
		fn commit_preview(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
			animator: &ProtocolObject<dyn UIContextMenuInteractionCommitAnimating>,
		) {
			if self.ivars().shown.get().is_none() || self.ivars().committing.replace(true) {
				return;
			}
			animator.setPreferredCommitStyle(UIContextMenuInteractionCommitStyle::Dismiss);
			let done = self.completion(true);
			animator.addCompletion(&done);
		}

		/// 選んだ項目の処理が画面を変えても動きが崩れないよう、閉じ終えてから伝える。
		#[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
		fn will_end(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
			animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
		) {
			if self.ivars().shown.get().is_none() {
				return;
			}
			self.ivars().ending.set(true);
			let done = self.completion(false);
			match animator {
				Some(animator) => animator.addCompletion(&done),
				None => done.call(()),
			}
		}
	}
);

impl MenuDelegate {
	/// 開いた回と終了の種類が一致した場合だけ完了を伝える。
	fn completion(&self, preview: bool) -> RcBlock<dyn Fn()> {
		let delegate = Weak::from_retained(&self.retain());
		let generation = self.ivars().generation.get();
		RcBlock::new(move || {
			ruvo_host_apple::callback(|| {
				if let Some(delegate) = delegate.load()
					&& delegate.ivars().generation.get() == generation
					&& delegate.ivars().committing.get() == preview
				{
					delegate.finish(preview);
				}
			});
		})
	}

	/// `location` のメニューを作る。
	fn configure(&self, location: CGPoint) -> Option<Retained<UIContextMenuConfiguration>> {
		// 表示内容を上書きする前に、前回の選択を前回の要素へ届ける。
		// プレビューの確定だけは、画面遷移のために UIKit の完了通知を待つ。
		if self.ivars().ending.get() {
			if self.ivars().committing.get() {
				return None;
			}
			self.finish(false);
		}
		let mtm = self.mtm();
		let controller = self.ivars().controller.load()?;
		let point = Point {
			x: location.x as f32,
			y: location.y as f32,
		};
		// 処理の途中で尋ねられたら、開かない。
		let (menu, shot) = controller
			.ivars()
			.events
			.with_host(&controller, |host| {
				let menu = host.engine.context_menu_at(point)?;
				let shot = host.menu_preview(menu.node);

				Some((menu, shot))
			})
			.flatten()?;
		let rect = CGRect::new(
			CGPoint::new(f64::from(menu.rect.x), f64::from(menu.rect.y)),
			CGSize::new(f64::from(menu.rect.width), f64::from(menu.rect.height)),
		);
		let generation = self.ivars().generation.get().wrapping_add(1);
		self.ivars().generation.set(generation);
		self.ivars().committing.set(false);
		let built = menu::build(self, &menu.title, &menu.items, move |delegate, index| {
			if delegate.ivars().generation.get() == generation {
				delegate.ivars().chosen.set(Some(index));
			}
		});
		let provider = RcBlock::new(move |_: NonNull<NSArray<UIMenuElement>>| {
			Retained::autorelease_return(built.clone())
		});

		self.ivars().shown.set(Some((menu.node, rect, menu.radii)));
		self.ivars().chosen.set(None);

		self.ivars().preview_press.set(menu.preview_press);

		// 通常のプレビューは押下の有無によらず UITargetedPreview の輪郭を保つ。
		// 専用の画面には UIKit が独自の角丸を付けるので、明示した別の中身だけに使う。
		let screen = shot.map(|(image, size, scale)| {
			RcBlock::new(move || {
				ruvo_host_apple::callback(|| {
					let screen = UIViewController::new(mtm);
					let image = UIImage::imageWithCGImage_scale_orientation(
						&image,
						f64::from(scale),
						UIImageOrientation::Up,
					);
					let picture = UIImageView::initWithImage(UIImageView::alloc(mtm), Some(&image));
					screen.setView(Some(&picture));
					screen.setPreferredContentSize(CGSize::new(
						f64::from(size.width),
						f64::from(size.height),
					));
					Retained::autorelease_return(screen)
				})
			})
		});
		let preview = screen
			.as_ref()
			.map_or(std::ptr::null_mut(), RcBlock::as_ptr);

		// SAFETY: block は UIKit がコピーして持ち、メインスレッドで呼ぶ。戻り値は autorelease で返す。
		Some(unsafe {
			UIContextMenuConfiguration::configurationWithIdentifier_previewProvider_actionProvider(
				None,
				preview,
				RcBlock::as_ptr(&provider),
				mtm,
			)
		})
	}

	/// 要素の枠を写して、浮かせるプレビューを作る。
	fn preview(&self) -> Option<Retained<UITargetedPreview>> {
		let mtm = self.mtm();
		let view = self.ivars().view.load()?;
		let (_, rect, radii) = self.ivars().shown.get()?;
		let snapshot = snapshot(&view, rect)?;
		let parameters = UIPreviewParameters::init(UIPreviewParameters::alloc(mtm));

		let path = outline(rect.size, radii);
		parameters.setVisiblePath(Some(&path));
		parameters.setShadowPath(Some(&path));
		parameters.setBackgroundColor(Some(&UIColor::clearColor()));

		let center = CGPoint::new(
			rect.origin.x + rect.size.width / 2.0,
			rect.origin.y + rect.size.height / 2.0,
		);
		let target =
			UIPreviewTarget::initWithContainer_center(UIPreviewTarget::alloc(mtm), &view, center);

		Some(UITargetedPreview::initWithView_parameters_target(
			UITargetedPreview::alloc(mtm),
			&snapshot,
			&parameters,
			&target,
		))
	}

	/// 閉じたことを、選んだ項目と一緒に一度だけ伝える。
	fn finish(&self, preview: bool) {
		self.ivars().ending.set(false);
		let Some((node, ..)) = self.ivars().shown.take() else {
			return;
		};
		let index = self.ivars().chosen.take();
		let preview = preview && self.ivars().preview_press.replace(false);

		if let Some(controller) = self.ivars().controller.load() {
			controller.drive(move |host| {
				if preview {
					host.engine.context_menu_preview_pressed(node);
				} else {
					host.engine.context_menu_closed(node, index);
				}
			});
		}
	}
}

/// メニューの起点だけを写す。長押し中の写しに子の押下先を引き継がない。
fn snapshot(view: &TextView, rect: CGRect) -> Option<Retained<UIView>> {
	view.resizableSnapshotViewFromRect_afterScreenUpdates_withCapInsets(
		rect,
		false,
		UIEdgeInsets {
			top: 0.0,
			left: 0.0,
			bottom: 0.0,
			right: 0.0,
		},
	)
}

/// 描画面にメニューの操作を付ける。返した受け手は、描画面が持ち続ける。
pub fn attach(view: &TextView, controller: &RootController) -> Retained<MenuDelegate> {
	let mtm = view.mtm();
	let delegate = MenuDelegate::alloc(mtm).set_ivars(Ivars {
		controller: Weak::from_retained(&controller.retain()),
		view: Weak::from_retained(&view.retain()),
		shown: Cell::new(None),
		preview_press: Cell::new(false),
		chosen: Cell::new(None),
		generation: Cell::new(0),
		ending: Cell::new(false),
		committing: Cell::new(false),
	});
	// SAFETY: NSObject の init の形と一致する。
	let delegate: Retained<MenuDelegate> = unsafe { msg_send![super(delegate), init] };
	let interaction = UIContextMenuInteraction::initWithDelegate(
		UIContextMenuInteraction::alloc(mtm),
		ProtocolObject::from_ref(&*delegate),
	);

	view.addInteraction(ProtocolObject::from_ref(&*interaction));
	delegate
}
