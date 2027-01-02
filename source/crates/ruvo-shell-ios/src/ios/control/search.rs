//! OS の検索欄。
//!
//! 編集中はこの欄が UIKit の入力先になる。Engine の入力欄 (text_view.rs) とは、入力先を
//! 奪い合うのではなく、最後に触れた方が持つ。始まりと終わりを Engine に伝え、前の欄のフォーカスを
//! 外して、キーボードに隠れない位置へ動かしてもらう。やめたら、物理キーを受ける画面に戻す。

use std::cell::{Cell, RefCell};

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIControlEvents, UIReturnKeyType, UISearchTextField, UITextField, UITextFieldDelegate,
	UITextInput, UITextInputTraits, UIView,
};
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport, NodeId};

use super::{Change, Moment, Part, listen, measured};
use crate::ios::controller::RootController;

/// 欄の知らせの届け先。
struct Ivars {
	controller: Weak<RootController>,
	/// アプリと最後に合わせた文字。
	known: RefCell<String>,
	/// 編集を始めたときの要素。画面から外した後でも、終わりを伝えられるように控える。
	node: Cell<Option<NodeId>>,
}

ruvo_host_apple::guarded_class!(
	/// 編集の始まりと終わり、決定のキーを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	struct SearchDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for SearchDelegate {}

	// SAFETY: 引数の型は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UITextFieldDelegate for SearchDelegate {
		/// 編集を始めた。
		#[unsafe(method(textFieldDidBeginEditing:))]
		fn began(&self, field: &UITextField) {
			if let Some(controller) = self.ivars().controller.load() {
				controller.ivars().typing.set(true);
				self.ivars().node.set(controller.control_node(field));
				controller.typing_changed(self.ivars().node.get(), true);
			}
		}

		/// 編集を終えた。変換中の文字が残っていれば UIKit が確定しているので、最後の値を伝える。
		#[unsafe(method(textFieldDidEndEditing:))]
		fn ended(&self, field: &UITextField) {
			if let Some(controller) = self.ivars().controller.load() {
				controller.ivars().typing.set(false);

				if text(field) != *self.ivars().known.borrow() {
					controller.control_moved(field, Moment::Changed);
				}

				controller.typing_changed(self.ivars().node.take(), false);
			}
		}

		/// 決定のキーを押した。変換の確定では呼ばれない。
		#[unsafe(method(textFieldShouldReturn:))]
		fn submitted(&self, field: &UITextField) -> bool {
			if let Some(controller) = self.ivars().controller.load() {
				controller.stop_typing(field);
				controller.control_moved(field, Moment::Ended);
			}

			true
		}
	}
);

/// 検索欄と、弱く参照される知らせの受け手。
pub struct Search {
	view: Retained<UISearchTextField>,
	delegate: Retained<SearchDelegate>,
}

/// 欄の今の文字。
fn text(field: &UITextField) -> String {
	field
		.text()
		.map(|text| text.to_string())
		.unwrap_or_default()
}

/// 標準の高さを返す。横は枠に合わせる。
pub fn supported(mtm: MainThreadMarker) -> ControlSupport {
	let view = UISearchTextField::new(mtm);
	let size = measured(&view, 0.0, CGSize::new(0.0, 36.0));

	ControlSupport {
		kind: ControlKind::Search,
		variant: "",
		width: 0.0,
		height: size.height.max(36.0) as f32,
		options: &["tint"],
	}
}

impl Search {
	/// 空の欄を作る。
	pub fn new(owner: &RootController) -> Self {
		let mtm = owner.mtm();
		let view = UISearchTextField::new(mtm);
		let delegate = SearchDelegate::alloc(mtm).set_ivars(Ivars {
			controller: Weak::from_retained(&owner.retain()),
			known: RefCell::default(),
			node: Cell::default(),
		});
		// SAFETY: NSObject の init の形と一致する。
		let delegate: Retained<SearchDelegate> = unsafe { msg_send![super(delegate), init] };

		view.setReturnKeyType(UIReturnKeyType::Search);
		view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
		listen(
			&view,
			owner,
			sel!(ruvoControlChanged:),
			UIControlEvents::EditingChanged,
		);

		Self { view, delegate }
	}

	/// アプリと合わせた文字を控える。
	fn remember(&self, text: &str) {
		text.clone_into(&mut self.delegate.ivars().known.borrow_mut());
	}

	/// 日本語などを変換している途中か。
	fn is_composing(&self) -> bool {
		self.view.markedTextRange().is_some()
	}
}

impl Part for Search {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 説明の文字と値を合わせる。変換中に書き直すと変換が消えるので、終わるまで待つ。
	fn update(&self, control: &Control, change: Change<'_>) {
		if change
			.last
			.is_none_or(|last| last.placeholder != control.placeholder)
		{
			self.view
				.setPlaceholder(Some(&NSString::from_str(&control.placeholder)));
		}

		if self.is_composing() {
			return;
		}

		self.remember(&control.text);

		if text(&self.view) != control.text {
			self.view.setText(Some(&NSString::from_str(&control.text)));
		}
	}

	/// 入力した文字を返す。変換中は伝えず、確定したときの知らせに任せる。
	fn event(&self) -> Option<ControlEvent> {
		if self.is_composing() {
			return None;
		}

		let text = text(&self.view);

		self.remember(&text);
		Some(ControlEvent::Text(text))
	}

	/// 入力を受ける欄。
	fn field(&self) -> Option<&UITextField> {
		Some(&self.view)
	}
}

impl RootController {
	/// 部品の要素を返す。並べ直す途中か、画面から外した後なら None。
	fn control_node(&self, field: &UITextField) -> Option<NodeId> {
		let overlays = self.ivars().overlays.try_borrow().ok()?;

		overlays.find_control(field, false).map(|(node, _)| node)
	}

	/// 編集の始まりと終わりを Engine に伝える。
	fn typing_changed(&self, node: Option<NodeId>, typing: bool) {
		if let Some(node) = node {
			self.drive(move |host| host.engine.control_focus(node, typing));
		}
	}

	/// 検索欄の編集をやめ、ほかに入力先がなければ、物理キーを受ける画面に戻す。
	///
	/// 部品の一覧を借りている間に呼ばない。キーボードが閉じる知らせが、この中で Engine に届く。
	pub(in crate::ios) fn stop_typing(&self, field: &UITextField) {
		field.resignFirstResponder();

		if !self.text_view().isFirstResponder() {
			self.becomeFirstResponder();
		}
	}

	/// 描画面を押したときに、検索欄を編集していればやめる。
	pub(in crate::ios) fn leave_search(&self) {
		if !self.ivars().typing.get() {
			return;
		}

		let field = self.ivars().overlays.borrow().active_field();

		if let Some(field) = field {
			self.stop_typing(&field);
		}
	}
}
