//! 起点を指す UIKit の吹き出し。輪を回す間は UIKit 内だけで処理する。

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSInteger, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIAdaptivePresentationControllerDelegate, UIModalPresentationStyle, UIPickerView,
	UIPickerViewDataSource, UIPickerViewDelegate, UIPopoverArrowDirection as Arrow,
	UIPopoverPresentationControllerDelegate, UIPresentationController, UITraitCollection, UIView,
	UIViewController,
};
use ruvo_platform::{DialogAnswer, DialogRequest, PopoverSpec, WheelColumn};

use super::controller::RootController;

/// 画面が表示されている間、UIKit が弱く参照する代理を保持する。
#[derive(Clone)]
pub struct PopoverScreen {
	pub screen: Retained<UIViewController>,
	_delegate: Retained<PopoverDelegate>,
}

/// 開いた時点の列を保持する。アプリが背後で更新されても回転中の値を上書きしない。
struct Target {
	owner: Weak<RootController>,
	id: u32,
	picker: Retained<UIPickerView>,
	columns: Vec<WheelColumn>,
	row_height: f64,
}

ruvo_host_apple::guarded_class!(
	/// 吹き出しと輪に応答する。
	// SAFETY: NSObject の初期化と破棄を継承し、UIKit のメインスレッドでだけ使う。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct PopoverDelegate;

	// SAFETY: NSObject の実装を継承する。
	unsafe impl NSObjectProtocol for PopoverDelegate {}

	// SAFETY: UIKit が渡すビューはメソッドが返るまで有効であり、個数は NSInteger に収まる。
	unsafe impl UIPickerViewDataSource for PopoverDelegate {
		/// 列の数。
		#[unsafe(method(numberOfComponentsInPickerView:))]
		fn components(&self, _view: &UIPickerView) -> NSInteger {
			self.ivars().columns.len() as NSInteger
		}

		/// 端を含む行数。
		#[unsafe(method(pickerView:numberOfRowsInComponent:))]
		fn rows(&self, _view: &UIPickerView, column: NSInteger) -> NSInteger {
			self.ivars()
				.columns
				.get(column as usize)
				.map_or(0, |c| (c.max - c.min + 1) as NSInteger)
		}
	}

	// SAFETY: UIKit の宣言に合わせた型で受け取り、文字列の所有権は method_id で管理する。
	unsafe impl UIPickerViewDelegate for PopoverDelegate {
		/// 要求された行だけを文字列にする。
		#[unsafe(method_id(pickerView:titleForRow:forComponent:))]
		fn title(
			&self,
			_view: &UIPickerView,
			row: NSInteger,
			column: NSInteger,
		) -> Option<Retained<NSString>> {
			let c = self.ivars().columns.get(column as usize)?;
			let number = c.min.checked_add(i32::try_from(row).ok()?)?;
			(c.min..=c.max)
				.contains(&number)
				.then(|| NSString::from_str(&format!("{}{number}{}", c.prefix, c.suffix)))
		}

		/// すべての列を同じ高さにする。
		#[unsafe(method(pickerView:rowHeightForComponent:))]
		fn height(&self, _view: &UIPickerView, _column: NSInteger) -> f64 {
			self.ivars().row_height
		}
	}

	// SAFETY: UIKit の宣言と同じ型を使い、画面と特性は呼び出し中だけ借りる。
	unsafe impl UIAdaptivePresentationControllerDelegate for PopoverDelegate {
		/// 幅の狭い端末でもシートに切り替えない。
		#[unsafe(method(adaptivePresentationStyleForPresentationController:))]
		fn style(&self, _screen: &UIPresentationController) -> UIModalPresentationStyle {
			on_panic!(UIModalPresentationStyle::None);
			UIModalPresentationStyle::None
		}

		/// 回転後も同じ形で表示する。
		#[unsafe(method(adaptivePresentationStyleForPresentationController:traitCollection:))]
		fn adapted(
			&self,
			_screen: &UIPresentationController,
			_traits: &UITraitCollection,
		) -> UIModalPresentationStyle {
			on_panic!(UIModalPresentationStyle::None);
			UIModalPresentationStyle::None
		}

		/// 利用者が閉じ終えた時点で全列をまとめて一度だけ返す。
		#[unsafe(method(presentationControllerDidDismiss:))]
		fn dismissed(&self, _screen: &UIPresentationController) {
			let delegate = self.retain();
			let target = delegate.ivars();
			if let Some(owner) = target.owner.load() {
				let values = target
					.columns
					.iter()
					.enumerate()
					.map(|(index, column)| {
						let row = target.picker.selectedRowInComponent(index as NSInteger);
						let number = if (0..=(column.max - column.min) as NSInteger).contains(&row)
						{
							column.min + row as i32
						} else {
							column.value
						};
						number.to_string()
					})
					.collect::<Vec<_>>();
				owner.finish_dialog(
					target.id,
					DialogAnswer {
						button: None,
						text: values.join(","),
					},
				);
			}
		}
	}

	// SAFETY: 閉じる通知は上の継承元で受け、追加のメソッドは実装しない。
	unsafe impl UIPopoverPresentationControllerDelegate for PopoverDelegate {}
);

/// 指す位置と辺を指定し、矢印や画面端を避けた領域に中身のビューを配置する。
fn panel(
	owner: &RootController,
	anchor: [f32; 4],
	spec: &PopoverSpec,
	content: &UIView,
	delegate: &PopoverDelegate,
) -> Option<Retained<UIViewController>> {
	let [x, y, w, h] = anchor.map(f64::from);
	let screen = UIViewController::new(owner.mtm());
	screen.setModalPresentationStyle(UIModalPresentationStyle::Popover);
	let popover = screen.popoverPresentationController()?;
	popover.setSourceView(Some(owner.text_view()));
	popover.setSourceRect(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)));
	popover.setPermittedArrowDirections(match spec.placement.as_str() {
		_ if !spec.arrow => Arrow::empty(),
		"bottom" => Arrow::Up,
		"top" => Arrow::Down,
		"right" => Arrow::Left,
		"left" => Arrow::Right,
		_ => Arrow::Any,
	});
	popover.setPassthroughViews(None);
	// SAFETY: UIKit は代理を弱く参照し、PopoverScreen がメインスレッドで画面と一緒に保持する。
	unsafe { popover.setDelegate(Some(ProtocolObject::from_ref(delegate))) };

	let container = screen.view()?;
	let safe = container.safeAreaLayoutGuide();
	let pad = f64::from(spec.padding);
	content.setTranslatesAutoresizingMaskIntoConstraints(false);
	container.addSubview(content);
	content
		.leadingAnchor()
		.constraintEqualToAnchor_constant(&safe.leadingAnchor(), pad)
		.setActive(true);
	content
		.trailingAnchor()
		.constraintEqualToAnchor_constant(&safe.trailingAnchor(), -pad)
		.setActive(true);
	content
		.topAnchor()
		.constraintEqualToAnchor_constant(&safe.topAnchor(), pad)
		.setActive(true);
	content
		.bottomAnchor()
		.constraintEqualToAnchor_constant(&safe.bottomAnchor(), -pad)
		.setActive(true);
	Some(screen)
}

impl PopoverScreen {
	/// 複数の列を一つの標準ピッカーにまとめる。
	pub fn new(owner: &RootController, request: &DialogRequest) -> Option<Self> {
		let spec = request.popover.as_ref()?;
		let mtm = owner.mtm();
		let picker = UIPickerView::new(mtm);
		let delegate = PopoverDelegate::alloc(mtm).set_ivars(Target {
			owner: Weak::from_retained(&owner.retain()),
			id: request.id,
			picker: picker.clone(),
			columns: spec.columns.clone(),
			row_height: f64::from(spec.row_height),
		});
		// SAFETY: メインスレッドで確保した NSObject を親の init で初期化し、所有権を受け取る。
		let delegate: Retained<PopoverDelegate> = unsafe { msg_send![super(delegate), init] };
		let screen = panel(owner, request.anchor?, spec, &picker, &delegate)?;
		screen.setPreferredContentSize(CGSize::new(
			f64::from(spec.width),
			f64::from(spec.row_height * 3 + spec.padding * 2),
		));
		picker.setDataSource(Some(ProtocolObject::from_ref(&*delegate)));
		picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
		for (index, column) in spec.columns.iter().enumerate() {
			picker.selectRow_inComponent_animated(
				(column.value - column.min) as NSInteger,
				index as NSInteger,
				false,
			);
		}

		Some(Self {
			screen,
			_delegate: delegate,
		})
	}
}
