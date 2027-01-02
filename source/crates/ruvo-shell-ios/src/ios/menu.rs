//! UIKit の操作と、長押しやダイアログで使うメニューを組み立てる。

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIAction, UIButton, UIContextMenuConfiguration, UIContextMenuInteraction,
	UIContextMenuInteractionAnimating, UIEvent, UIMenu, UIMenuElement, UIMenuElementAttributes,
	UIMenuElementState, UIMenuOptions,
};
use ruvo_platform::{DialogAnswer, DialogButton, DialogRole, Lifecycle};

use super::controller::RootController;

/// 表示する名前と選択時の処理を UIKit に渡す。処理は項目が解放されるまで使えるようにする。
pub(super) fn action(
	mtm: MainThreadMarker,
	label: &str,
	choose: impl Fn() + 'static,
) -> Retained<UIAction> {
	let chosen = RcBlock::new(move |_: NonNull<UIAction>| ruvo_host_apple::callback(&choose));

	// SAFETY: block は UIKit がコピーして持ち、メインスレッドで呼ぶ。引数の型は宣言に合わせた。
	unsafe {
		UIAction::actionWithTitle_image_identifier_handler(
			&NSString::from_str(label),
			None,
			None,
			RcBlock::as_ptr(&chosen),
			mtm,
		)
	}
}

/// 共通の SVG を最大 22 pt のテンプレート画像にし、選択や無効の色は UIKit に任せる。
#[cfg(feature = "svg")]
fn icon(
	renderer: &mut ruvo_render_cpu::CpuRenderer,
	xml: &str,
) -> Option<Retained<objc2_ui_kit::UIImage>> {
	use objc2_ui_kit::{UIImage, UIImageOrientation, UIImageRenderingMode};

	let vector = ruvo_svg::parse(xml.as_bytes()).ok()?;
	let side = vector.size.width.max(vector.size.height);

	if !(0.01..=65536.0).contains(&side) {
		return None;
	}

	let scene = ruvo_platform::Scene {
		size: vector.size,
		scale: 66.0 / side,
		background: ruvo_platform::Color::TRANSPARENT,
		commands: vector.commands,
	};
	let image = super::surface::image(renderer, &scene)?;
	let ui = UIImage::imageWithCGImage_scale_orientation(&image, 3.0, UIImageOrientation::Up);

	Some(ui.imageWithRenderingMode(UIImageRenderingMode::AlwaysTemplate))
}

/// 空のグループを作らず、サブメニューの操作が要らない区切りを UIKit に依頼する。
fn section(mtm: MainThreadMarker, items: &[Retained<UIMenuElement>]) -> Retained<UIMenuElement> {
	UIMenu::menuWithTitle_image_identifier_options_children(
		&NSString::from_str(""),
		None,
		None,
		UIMenuOptions::DisplayInline,
		&NSArray::from_retained_slice(items),
		mtm,
	)
	.into_super()
}

/// 項目の順と状態を保ったメニューを作る。閉じた画面を保持しないよう、選択の届け先は弱参照にする。
pub(super) fn build<T: MainThreadOnly + Message + 'static>(
	owner: &T,
	title: &str,
	buttons: &[DialogButton],
	choose: impl Fn(&T, usize) + Copy + 'static,
) -> Retained<UIMenu> {
	let mtm = owner.mtm();
	let mut items: Vec<Retained<UIMenuElement>> = Vec::with_capacity(buttons.len());

	let mut groups = Vec::new();
	#[cfg(feature = "svg")]
	let mut renderer = None;

	for (index, button) in buttons.iter().enumerate() {
		if button.separator_before && !items.is_empty() {
			groups.push(section(mtm, &items));
			items.clear();
		}

		let target = Weak::from_retained(&owner.retain());
		let item = action(mtm, &button.label, move || {
			if let Some(target) = target.load() {
				choose(&target, index);
			}
		});
		let mut attributes = UIMenuElementAttributes::empty();

		attributes.set(UIMenuElementAttributes::Disabled, button.disabled);
		attributes.set(
			UIMenuElementAttributes::Destructive,
			button.role == DialogRole::Destructive,
		);
		item.setAttributes(attributes);

		#[cfg(feature = "svg")]
		if !button.icon.is_empty() {
			let renderer = renderer.get_or_insert_with(ruvo_render_cpu::CpuRenderer::new);

			if let Some(image) = icon(renderer, &button.icon) {
				item.setImage(Some(&image));
			}
		}

		if button.checked {
			item.setState(UIMenuElementState::On);
		}

		items.push(item.into_super());
	}

	if !groups.is_empty() {
		groups.push(section(mtm, &items));
		items = groups;
	}

	UIMenu::menuWithTitle_children(
		&NSString::from_str(title),
		&NSArray::from_retained_slice(&items),
		mtm,
	)
}

/// UIKit の表示開始前と、利用者の操作を受け付ける期間、終了通知待ちを分ける。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
	Waiting,
	Presenting,
	Ending,
}

/// メニューを閉じたときの届け先。
pub struct Target {
	controller: Weak<RootController>,
	/// ダイアログの番号。画面に配置するボタンのときは None。
	dialog: Option<u32>,
	chosen: Cell<Option<usize>>,
	phase: Cell<Phase>,
	/// 同じボタンを続けて使う場合に、古いアニメーションの終了を見分ける。
	generation: Cell<u64>,
	/// メニューのために画面が物理キーの受け取りを譲ったときだけ、閉じた後に戻す。
	resume_keys: Cell<bool>,
	/// 計測の番号。
	operation: Cell<u32>,
	/// 選んだ項目をアプリに伝え終えた。閉じ終えたときに、選択なしの通知を重ねない。
	delivered: Cell<bool>,
}

/// メニューを閉じる間に画面が外れたり、別の入力欄が編集を始めたりしていれば戻さない。
fn resume_keys(owner: &RootController) {
	let state = owner.ivars();
	let canvas = owner.text_view();
	let presented = owner.presentedViewController();

	if state.lifecycle.get() == Lifecycle::Active
		&& state.events.ready()
		&& state.dialog.borrow().is_none()
		&& !state.typing.get()
		&& !canvas.is_editing()
		&& canvas.window().is_some_and(|window| window.isKeyWindow())
		&& presented.is_none_or(|view| view.isBeingDismissed())
		&& !owner.isFirstResponder()
	{
		owner.becomeFirstResponder();
	}
}

ruvo_host_apple::guarded_class!(
	/// 画面に配置するボタンと、ダイアログを開くための見えないボタン。
	// SAFETY: 上書きするメソッドでは super を呼ぶ。Drop はない。
	#[unsafe(super(UIButton))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	pub struct MenuButton;

	// SAFETY: 継承した UIButton が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for MenuButton {}

	impl MenuButton {
		/// 一時ボタンは配置の基準にだけ使い、次のタップを受け取らない。
		// SAFETY: UIView と同じ座標とイベントを呼び出し中だけ借りて渡す。
		#[unsafe(method(pointInside:withEvent:))]
		fn contains_touch(&self, point: CGPoint, event: Option<&UIEvent>) -> bool {
			self.ivars().dialog.is_none()
				&& unsafe { msg_send![super(self), pointInside: point, withEvent: event] }
		}

		/// 開くときの項目を SDK に覚えさせる。ダイアログは SDK での依頼時に記録済み。
		// SAFETY: UIControl と同じ引数を呼び出しの間だけ借りる。UIKit からメインスレッドで届く。
		#[unsafe(method(contextMenuInteraction:willDisplayMenuForConfiguration:animator:))]
		fn will_display(
			&self,
			interaction: &UIContextMenuInteraction,
			configuration: &UIContextMenuConfiguration,
			animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
		) {
			// 標準メニュー中に描画面のキーボードを呼ばないよう、物理キーだけを UIKit に譲る。
			// 一時的なボタンで開く場合も同じ。編集中の入力欄と検索欄には触れない。
			let target = self.ivars();
			if target.dialog.is_none() && target.phase.get() == Phase::Ending {
				self.complete();
			}
			if target.dialog.is_none() {
				target.operation.set(super::timing::button_operation());
			}
			target.generation.set(target.generation.get().wrapping_add(1));
			target.delivered.set(false);
			target.phase.set(Phase::Presenting);

			if let Some(owner) = target.controller.load()
				&& owner.isFirstResponder()
				&& !owner.ivars().typing.get()
				&& !owner.text_view().is_editing()
				&& owner.resignFirstResponder()
			{
				target.resume_keys.set(true);
			}

			// SAFETY: UIControl の指定に従い、親に同じ引数をそのまま渡す。
			let _: () = unsafe {
				msg_send![
					super(self),
					contextMenuInteraction: interaction,
					willDisplayMenuForConfiguration: configuration,
					animator: animator,
				]
			};

			if target.dialog.is_none() {
				self.notify(true);
			}
		}

		/// メニューが閉じ始めた。選ばずに閉じた場合は、閉じ終えてから伝える。
		// SAFETY: 引数の型は UIControl の宣言に合わせた。呼び出しの間だけ借りる。
		#[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
		fn will_end(
			&self,
			interaction: &UIContextMenuInteraction,
			configuration: &UIContextMenuConfiguration,
			animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
		) {
			let generation = self.ivars().generation.get();
			let operation = self.ivars().operation.get();

			super::timing::mark_for(operation, "menu will end");
			if self.ivars().phase.get() == Phase::Presenting {
				self.ivars().phase.set(Phase::Ending);
			}
			// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
			let _: () = unsafe {
				msg_send![
					super(self),
					contextMenuInteraction: interaction,
					willEndForConfiguration: configuration,
					animator: animator,
				]
			};
			let target = self.ivars();
			let controller = target.controller.clone();
			let resume = target.dialog.is_none() && target.resume_keys.get();
			let button = Weak::from_retained(&self.retain());
			let end = if animator.is_some() {
				"menu animator completion"
			} else {
				"menu end fallback (no animator)"
			};
			let done = RcBlock::new(move || {
				ruvo_host_apple::callback(|| {
					super::timing::mark_for(operation, end);
					if let Some(button) = button.load() {
						if button.ivars().generation.get() == generation && button.ivars().phase.get() == Phase::Ending {
							button.complete();
						}
					} else if let Some(owner) = controller.load() {
						if resume {
							resume_keys(&owner);
						}
						owner.retry_blocked_later();
					}
				});
			});

			match animator {
				Some(animator) => animator.addCompletion(&done),
				None => {
					// 項目の UIAction が後に続くことがある。この呼び出しの中で取り消し扱いにせず、
					// 次の実行ループで終える。
					let done = MainThreadBound::new(done, self.mtm());

					DispatchQueue::main().exec_async(move || {
						ruvo_host_apple::callback(|| {
							if let Some(mtm) = MainThreadMarker::new() {
								done.get(mtm).call(());
							}
						});
					});
				}
			}
		}
	}
);

impl MenuButton {
	/// ボタンの閉じた知らせを受ける画面は、弱参照で持つ。
	pub(super) fn new(
		owner: &RootController,
		frame: CGRect,
		dialog: Option<u32>,
	) -> Retained<Self> {
		let button = Self::alloc(owner.mtm()).set_ivars(Target {
			controller: Weak::from_retained(&owner.retain()),
			dialog,
			chosen: Cell::new(None),
			phase: Cell::new(Phase::Waiting),
			generation: Cell::new(0),
			resume_keys: Cell::new(false),
			delivered: Cell::new(false),
			operation: Cell::new(dialog.unwrap_or_else(super::timing::button_operation)),
		});

		// SAFETY: UIButton の initWithFrame: の形と一致する。メインスレッドでだけ作る。
		unsafe { msg_send![super(button), initWithFrame: frame] }
	}

	/// 元のタップの処理を抜けてから開く。待つ間に取り消されたボタンは開かない。
	pub(super) fn present(&self) {
		let button = MainThreadBound::new(Weak::from_retained(&self.retain()), self.mtm());
		DispatchQueue::main().exec_async(move || {
			ruvo_host_apple::callback(|| {
				if let Some(mtm) = MainThreadMarker::new()
					&& let Some(button) = button.get(mtm).load()
					&& button.superview().is_some()
				{
					button.ivars().phase.set(Phase::Presenting);
					button.performPrimaryAction();
				}
			});
		});
	}

	/// UIKit が描画面へ新しい操作を渡した時点で、前回の終了通知が遅れていれば先に届ける。
	pub(super) fn finish_if_closed(&self) {
		match self.ivars().phase.get() {
			Phase::Waiting => {}
			Phase::Presenting if self.isHeld() => {}
			_ => self.complete(),
		}
	}

	/// 終了通知と次のタップが前後しても、表示した回の選択だけを渡す。
	fn complete(&self) {
		let target = self.ivars();

		super::timing::mark_for(target.operation.get(), "menu complete");

		if let Some(owner) = target.controller.load() {
			owner.retry_blocked_later();
		}

		if let Some(id) = target.dialog {
			// 通常は選択を先に伝えていて、ここの答えは使われない。
			super::timing::mark_for(
				target.operation.get(),
				if target.delivered.get() {
					"finish_dialog ignored (already delivered)"
				} else if target.chosen.get().is_some() {
					"finish_dialog fallback (choice)"
				} else {
					"finish_dialog fallback (cancel)"
				},
			);

			if let Some(owner) = target.controller.load() {
				owner.finish_dialog(
					id,
					DialogAnswer {
						button: target.chosen.take(),
						text: String::new(),
					},
				);
			}

			// 選択を先に伝えた場合は、ここでボタンを外す。
			if target.delivered.get() {
				self.detach();
			}
		} else {
			target.phase.set(Phase::Waiting);
			if target.resume_keys.take()
				&& let Some(owner) = target.controller.load()
			{
				resume_keys(&owner);
			}
			if !target.delivered.get() {
				self.notify(false);
			}
		}
	}

	/// 一時ボタンを取り除くときだけ入力先を戻す。後から届いた完了処理では戻さない。
	pub(super) fn detach(&self) {
		self.ivars().phase.set(Phase::Waiting);
		self.removeFromSuperview();
		let resume = self.ivars().resume_keys.take();
		let Some(owner) = self.ivars().controller.load() else {
			return;
		};

		owner
			.ivars()
			.retiring
			.borrow_mut()
			.retain(|button| !std::ptr::eq(&**button, self));

		if resume {
			// 選択で次のメニューを開いたときは、戻す役目を新しいボタンに引き継ぐ。
			match owner.menu_button() {
				Some(next) if !std::ptr::eq(&*next, self) => next.ivars().resume_keys.set(true),
				_ => resume_keys(&owner),
			}
		}
	}

	/// 選択を覚え、閉じる動きを待たずにアプリへ伝える。
	///
	/// 終了の完了通知は、メニューが見えなくなった後もしばらく届かない。UIKit の操作の処理を
	/// 抜けてから伝え、画面の移動をメニューの終了と重ねて始める。
	pub(super) fn choose(&self, index: usize) {
		self.ivars().chosen.set(Some(index));

		super::timing::mark_for(self.ivars().operation.get(), "UIAction choose");

		let generation = self.ivars().generation.get();
		let button = MainThreadBound::new(Weak::from_retained(&self.retain()), self.mtm());
		DispatchQueue::main().exec_async(move || {
			ruvo_host_apple::callback(|| {
				if let Some(mtm) = MainThreadMarker::new()
					&& let Some(button) = button.get(mtm).load()
					&& button.ivars().generation.get() == generation
				{
					button.deliver();
				}
			});
		});
	}

	/// まだ届けていない選択を伝える。ボタンは、閉じる動きが終わるまで画面に残す。
	fn deliver(&self) {
		let target = self.ivars();
		let Some(index) = target.chosen.get() else {
			return;
		};

		if let Some(id) = target.dialog {
			let Some(owner) = target.controller.load() else {
				return;
			};

			target.delivered.set(true);
			target.chosen.set(None);
			owner.answer_menu(
				id,
				DialogAnswer {
					button: Some(index),
					text: String::new(),
				},
			);
		} else {
			target.delivered.set(true);
			self.notify(false);
		}

		super::timing::mark_for(target.operation.get(), "choice delivered");
	}

	/// 画面から既に外れたボタンの通知は捨てる。項目を選ぶ操作は長押しと同じ押下として扱う。
	fn notify(&self, opening: bool) {
		let Some(owner) = self.ivars().controller.load() else {
			return;
		};
		let Some((node, _)) = owner
			.ivars()
			.overlays
			.try_borrow()
			.ok()
			.and_then(|views| views.find_control(self, false))
		else {
			return;
		};
		let chosen = self.ivars().chosen.take();
		let operation = self.ivars().operation.get();

		owner.in_order(move |screen| {
			// 項目を選んだときだけ、反映と次の描画まで計測の続きにする。
			let _scope = chosen.map(|_| super::timing::cause(operation));

			screen.drive_now(|host| {
				if opening {
					host.engine.context_menu_opened(node);
				} else {
					host.engine.context_menu_closed(node, chosen);
				}
			});
		});
	}
}
