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
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIAction, UIBezierPath, UIColor, UIContextMenuConfiguration, UIContextMenuInteraction,
	UIContextMenuInteractionAnimating, UIContextMenuInteractionDelegate, UIEdgeInsets, UIImage,
	UIImageOrientation, UIImageView, UIMenu, UIMenuElement, UIMenuElementAttributes,
	UIMenuElementState, UIPreviewParameters, UIPreviewTarget, UITargetedPreview, UIViewController,
};
use ruvo_platform::{DialogRole, NodeId, Point};

use super::controller::RootController;
use super::text_view::TextView;

/// プレビューの角の丸み。
const RADIUS: f64 = 12.0;

/// メニューの受け手が持つ状態。
pub struct Ivars {
	controller: Weak<RootController>,
	view: Weak<TextView>,
	/// 開いているメニューの要素と、プレビューの枠。
	shown: Cell<Option<(NodeId, CGRect)>>,
	/// 選んだ項目の番号。
	chosen: Cell<Option<usize>>,
}

define_class!(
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
			let Some((node, _)) = self.ivars().shown.get() else {
				return;
			};

			if let Some(controller) = self.ivars().controller.load() {
				controller.drive(|host| host.engine.context_menu_opened(node));
			}
		}

		/// 選んだ項目の処理が画面を変えても動きが崩れないよう、閉じ終えてから伝える。
		#[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
		fn will_end(
			&self,
			_interaction: &UIContextMenuInteraction,
			_configuration: &UIContextMenuConfiguration,
			animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
		) {
			let delegate = Weak::from_retained(&self.retain());
			let done = RcBlock::new(move || {
				if let Some(delegate) = delegate.load() {
					delegate.finish();
				}
			});

			match animator {
				Some(animator) => animator.addCompletion(&done),
				None => done.call(()),
			}
		}
	}
);

impl MenuDelegate {
	/// `location` のメニューを作る。
	fn configure(&self, location: CGPoint) -> Option<Retained<UIContextMenuConfiguration>> {
		let mtm = self.mtm();
		let controller = self.ivars().controller.load()?;
		let point = Point {
			x: location.x as f32,
			y: location.y as f32,
		};
		// 処理の途中で尋ねられたら、開かない。
		let (menu, shot) = {
			let mut host = controller.ivars().host.try_borrow_mut().ok()?;
			let host = host.as_mut()?;
			let menu = host.engine.context_menu_at(point)?;
			let shot = host.menu_preview(menu.node);

			(menu, shot)
		};
		let rect = CGRect::new(
			CGPoint::new(f64::from(menu.rect.x), f64::from(menu.rect.y)),
			CGSize::new(f64::from(menu.rect.width), f64::from(menu.rect.height)),
		);
		let mut items: Vec<Retained<UIMenuElement>> = Vec::new();

		for (index, button) in menu.items.iter().enumerate() {
			let delegate = Weak::from_retained(&self.retain());
			let chosen = RcBlock::new(move |_: NonNull<UIAction>| {
				if let Some(delegate) = delegate.load() {
					delegate.ivars().chosen.set(Some(index));
				}
			});
			// SAFETY: block は UIKit がコピーして持ち、メインスレッドで呼ぶ。引数の型は宣言に合わせた。
			let action = unsafe {
				UIAction::actionWithTitle_image_identifier_handler(
					&NSString::from_str(&button.label),
					None,
					None,
					RcBlock::as_ptr(&chosen),
					mtm,
				)
			};
			let mut attributes = UIMenuElementAttributes::empty();

			attributes.set(UIMenuElementAttributes::Disabled, button.disabled);
			attributes.set(
				UIMenuElementAttributes::Destructive,
				button.role == DialogRole::Destructive,
			);
			action.setAttributes(attributes);

			if button.checked {
				action.setState(UIMenuElementState::On);
			}

			items.push(action.into_super());
		}

		let built = UIMenu::menuWithTitle_children(
			&NSString::from_str(&menu.title),
			&NSArray::from_retained_slice(&items),
			mtm,
		);
		let provider = RcBlock::new(move |_: NonNull<NSArray<UIMenuElement>>| {
			Retained::autorelease_return(built.clone())
		});

		self.ivars().shown.set(Some((menu.node, rect)));
		self.ivars().chosen.set(None);

		// `preview` があれば、その画像を置いた画面を OS に渡す。
		let screen = shot.map(|(image, size, scale)| {
			let image = UIImage::imageWithCGImage_scale_orientation(
				&image,
				f64::from(scale),
				UIImageOrientation::Up,
			);

			RcBlock::new(move || {
				let screen = UIViewController::new(mtm);
				let view = UIImageView::initWithImage(UIImageView::alloc(mtm), Some(&image));

				screen.setView(Some(&view));
				screen.setPreferredContentSize(CGSize::new(
					f64::from(size.width),
					f64::from(size.height),
				));
				Retained::autorelease_return(screen)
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
		let (_, rect) = self.ivars().shown.get()?;
		let snapshot = view.resizableSnapshotViewFromRect_afterScreenUpdates_withCapInsets(
			rect,
			false,
			UIEdgeInsets {
				top: 0.0,
				left: 0.0,
				bottom: 0.0,
				right: 0.0,
			},
		)?;
		let bounds = CGRect::new(CGPoint::new(0.0, 0.0), rect.size);
		let parameters = UIPreviewParameters::init(UIPreviewParameters::alloc(mtm));

		parameters.setVisiblePath(Some(&UIBezierPath::bezierPathWithRoundedRect_cornerRadius(
			bounds, RADIUS,
		)));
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
	fn finish(&self) {
		let Some((node, _)) = self.ivars().shown.take() else {
			return;
		};
		let index = self.ivars().chosen.take();

		if let Some(controller) = self.ivars().controller.load() {
			controller.drive(|host| host.engine.context_menu_closed(node, index));
		}
	}
}

/// 描画面にメニューの操作を付ける。返した受け手は、描画面が持ち続ける。
pub fn attach(view: &TextView, controller: &RootController) -> Retained<MenuDelegate> {
	let mtm = view.mtm();
	let delegate = MenuDelegate::alloc(mtm).set_ivars(Ivars {
		controller: Weak::from_retained(&controller.retain()),
		view: Weak::from_retained(&view.retain()),
		shown: Cell::new(None),
		chosen: Cell::new(None),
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
