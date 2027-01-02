//! 縦に回して1つを選ぶ輪。

use std::cell::RefCell;

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSInteger, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{UIPickerView, UIPickerViewDataSource, UIPickerViewDelegate, UIView};
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport};

use super::{Change, Moment, Part, measured};
use crate::ios::controller::RootController;

/// 候補と、選んだことの届け先。
struct Ivars {
	controller: Weak<RootController>,
	items: RefCell<Vec<Retained<NSString>>>,
}

ruvo_host_apple::guarded_class!(
	/// 候補を UIPickerView に渡し、選んだことを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	struct WheelSource;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for WheelSource {}

	// SAFETY: 引数と戻り値の型は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UIPickerViewDataSource for WheelSource {
		/// 輪は1本。
		#[unsafe(method(numberOfComponentsInPickerView:))]
		fn components(&self, _view: &UIPickerView) -> NSInteger {
			1
		}

		/// 候補の数。
		#[unsafe(method(pickerView:numberOfRowsInComponent:))]
		fn rows(&self, _view: &UIPickerView, _component: NSInteger) -> NSInteger {
			self.ivars().items.borrow().len() as NSInteger
		}
	}

	// SAFETY: UIPickerViewDataSource と同じ。
	unsafe impl UIPickerViewDelegate for WheelSource {
		/// 候補の文字。
		#[unsafe(method_id(pickerView:titleForRow:forComponent:))]
		fn title(
			&self,
			_view: &UIPickerView,
			row: NSInteger,
			_component: NSInteger,
		) -> Option<Retained<NSString>> {
			usize::try_from(row)
				.ok()
				.and_then(|row| self.ivars().items.borrow().get(row).cloned())
		}

		/// 輪が止まった。
		#[unsafe(method(pickerView:didSelectRow:inComponent:))]
		fn selected(&self, view: &UIPickerView, _row: NSInteger, _component: NSInteger) {
			if let Some(controller) = self.ivars().controller.load() {
				controller.control_moved(view, Moment::Changed);
			}
		}
	}
);

/// 輪と、弱く参照される候補の持ち主。
pub struct Wheel {
	view: Retained<UIPickerView>,
	source: Retained<WheelSource>,
}

/// 標準の高さを返す。横は枠に合わせる。
pub fn supported(mtm: MainThreadMarker) -> ControlSupport {
	let size = measured(&UIPickerView::new(mtm), 0.0, CGSize::new(320.0, 216.0));

	ControlSupport {
		kind: ControlKind::Wheel,
		variant: "",
		width: 0.0,
		height: size.height as f32,
		options: &[],
	}
}

impl Wheel {
	/// 空の輪を作る。
	pub fn new(owner: &RootController) -> Self {
		let mtm = owner.mtm();
		let source = WheelSource::alloc(mtm).set_ivars(Ivars {
			controller: Weak::from_retained(&owner.retain()),
			items: RefCell::default(),
		});
		// SAFETY: NSObject の init の形と一致する。
		let source: Retained<WheelSource> = unsafe { msg_send![super(source), init] };
		let view = UIPickerView::new(mtm);

		view.setDataSource(Some(ProtocolObject::from_ref(&*source)));
		view.setDelegate(Some(ProtocolObject::from_ref(&*source)));

		Self { view, source }
	}
}

impl Part for Wheel {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 候補と、選んだ番号を合わせる。
	fn update(&self, control: &Control, change: Change<'_>) {
		if !change.sync {
			return;
		}

		let is_new = change.last.is_none_or(|last| last.items != control.items);

		if is_new {
			let items = control.items.iter().map(|item| NSString::from_str(item));

			*self.source.ivars().items.borrow_mut() = items.collect();
			self.view.reloadAllComponents();
		}

		let row = control.value.unwrap_or_default().max(0.0) as usize;

		// ない行を選ぶと、UIKit は例外を投げる。
		if row < control.items.len() && self.view.selectedRowInComponent(0) != row as NSInteger {
			self.view
				.selectRow_inComponent_animated(row as NSInteger, 0, !is_new);
		}
	}

	/// 止まった行の番号を返す。
	fn event(&self) -> Option<ControlEvent> {
		let row = self.view.selectedRowInComponent(0);

		(row >= 0).then_some(ControlEvent::Change(row as f32))
	}
}
