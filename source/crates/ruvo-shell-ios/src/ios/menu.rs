//! UIKit の操作と、長押しやダイアログで使うメニューを組み立てる。

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIAction, UIButton, UIContextMenuConfiguration, UIContextMenuInteraction,
	UIContextMenuInteractionAnimating, UIMenu, UIMenuElement, UIMenuElementAttributes,
	UIMenuElementState,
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

/// 項目の順と状態を保ったメニューを作る。閉じた画面を保持しないよう、選択の届け先は弱参照にする。
pub(super) fn build<T: MainThreadOnly + Message + 'static>(
	owner: &T,
	title: &str,
	buttons: &[DialogButton],
	choose: impl Fn(&T, usize) + Copy + 'static,
) -> Retained<UIMenu> {
	let mtm = owner.mtm();
	let mut items: Vec<Retained<UIMenuElement>> = Vec::with_capacity(buttons.len());

	for (index, button) in buttons.iter().enumerate() {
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

		if button.checked {
			item.setState(UIMenuElementState::On);
		}

		items.push(item.into_super());
	}

	UIMenu::menuWithTitle_children(
		&NSString::from_str(title),
		&NSArray::from_retained_slice(&items),
		mtm,
	)
}

/// メニューを閉じたときの届け先。
pub struct Target {
	controller: Weak<RootController>,
	/// ダイアログの番号。画面に配置するボタンのときは None。
	dialog: Option<u32>,
	chosen: Cell<Option<usize>>,
	/// メニューのために画面が物理キーの受け取りを譲ったときだけ、閉じた後に戻す。
	resume_keys: Cell<bool>,
}

/// メニューを閉じる間に画面が外れたり、別の入力欄が編集を始めたりしていれば戻さない。
fn resume_keys(owner: &RootController) {
	let state = owner.ivars();
	let canvas = owner.text_view();
	let presented = owner.presentedViewController();

	if state.lifecycle.get() == Lifecycle::Active
		&& state.events.ready()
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
			// 編集中の入力欄と検索欄、従来のダイアログの入力先は変えない。
			let target = self.ivars();

			if target.dialog.is_none()
				&& let Some(owner) = target.controller.load()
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

		/// メニューが閉じ始めた。選んだ項目の処理が先に届くよう、閉じ終えてから伝える。
		// SAFETY: 引数の型は UIControl の宣言に合わせた。呼び出しの間だけ借りる。
		#[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
		fn will_end(
			&self,
			interaction: &UIContextMenuInteraction,
			configuration: &UIContextMenuConfiguration,
			animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
		) {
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
			let (controller, dialog) = (target.controller.clone(), target.dialog);
			let resume = target.resume_keys.take();
			let button = Weak::from_retained(&self.retain());
			let done = RcBlock::new(move || {
				ruvo_host_apple::callback(|| {
					// 選択と中止のどちらでも、ボタンが既に外れていても、画面だけで判断する。
					// 先に戻し、続く SDK の処理が新しい入力先を選べるようにする。
					if resume && let Some(owner) = controller.load() {
						resume_keys(&owner);
					}

					if let Some(id) = dialog {
						if let Some(controller) = controller.load() {
							controller.finish_dialog(id, DialogAnswer::default());
						}
					} else if let Some(button) = button.load() {
						button.notify(false);
					}
				});
			});

			match animator {
				Some(animator) => animator.addCompletion(&done),
				None => done.call(()),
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
			resume_keys: Cell::new(false),
		});

		// SAFETY: UIButton の initWithFrame: の形と一致する。メインスレッドでだけ作る。
		unsafe { msg_send![super(button), initWithFrame: frame] }
	}

	/// 選択を覚え、閉じ終えたときに一度だけ知らせる。
	pub(super) fn choose(&self, index: usize) {
		self.ivars().chosen.set(Some(index));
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

		owner.drive(move |host| {
			if opening {
				host.engine.context_menu_opened(node);
			} else {
				host.engine.context_menu_closed(node, chosen);
			}
		});
	}
}
