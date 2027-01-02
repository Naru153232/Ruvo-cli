//! macOS の共有の一覧を開き、選んだか閉じたかを Engine に返す。

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::{NSSharingService, NSSharingServicePicker, NSSharingServicePickerDelegate};
use objc2_foundation::{
	NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL,
};
use ruvo_platform::{DeviceError, ServiceReply, ShareContent};

use super::view::HostView;

/// 開いている一覧。代理は弱く参照されるので、一緒に持つ。
pub struct Sharing {
	token: u64,
	picker: Retained<NSSharingServicePicker>,
	_delegate: Retained<PickerDelegate>,
}

/// 結果の届け先と、メールなどが件名に使う題名。
struct Target {
	view: Weak<HostView>,
	title: String,
}

ruvo_host_apple::guarded_class!(
	/// 共有先が選ばれたか、一覧が閉じたかを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct PickerDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for PickerDelegate {}

	// SAFETY: 引数の型と順序は AppKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl NSSharingServicePickerDelegate for PickerDelegate {
		/// 選ばれた共有先に題名を渡す。選ばずに閉じたときは共有先が空になる。
		#[unsafe(method(sharingServicePicker:didChooseSharingService:))]
		fn chosen(&self, picker: &NSSharingServicePicker, service: Option<&NSSharingService>) {
			let target = self.ivars();

			if let Some(service) = service
				&& !target.title.is_empty()
			{
				service.setSubject(Some(&NSString::from_str(&target.title)));
			}

			if let Some(view) = target.view.load() {
				// この先の画面で送ったかどうかは、共有先によっては分からない。
				view.close_share(
					picker,
					if service.is_some() {
						Ok(ServiceReply::Done)
					} else {
						Err(DeviceError::Cancelled)
					},
				);
			}
		}
	}
);

impl HostView {
	/// マウスの位置に一覧を開く。
	pub fn open_share(&self, token: u64, content: &ShareContent) {
		let Some(items) = share_items(content) else {
			return self.service_result(token, Err(DeviceError::Invalid));
		};
		let delegate = PickerDelegate::alloc(self.mtm()).set_ivars(Target {
			view: Weak::from_retained(&self.retain()),
			title: content.title.clone(),
		});
		// SAFETY: NSObject の init の形と一致する。
		let delegate: Retained<PickerDelegate> = unsafe { msg_send![super(delegate), init] };
		// SAFETY: 並べた値は NSString と NSURL だけで、どちらも共有できる型である。
		let picker = unsafe {
			NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items)
		};

		picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
		self.ivars().share.replace(Some(Sharing {
			token,
			picker,
			_delegate: delegate,
		}));
		// 一覧は閉じるまで戻らないことがあるので、依頼の反映が終わった次の番に開く。
		self.timer(0.0, move |view| view.show_share(token));
	}

	/// 預かった一覧を開く。開く前に中止されていれば何もしない。
	fn show_share(&self, token: u64) {
		let picker = self
			.ivars()
			.share
			.borrow()
			.as_ref()
			.filter(|item| item.token == token)
			.map(|item| item.picker.clone());

		if let Some(picker) = picker {
			picker.showRelativeToRect_ofView_preferredEdge(
				NSRect::new(self.share_point(), NSSize::new(1.0, 1.0)),
				self,
				NSRectEdge::MinY,
			);
		}
	}

	/// 一覧を出す位置。キーボードで押したときなど、マウスが外にあれば中央にする。
	fn share_point(&self) -> NSPoint {
		let size = self.bounds().size;
		let center = NSPoint::new(size.width / 2.0, size.height / 2.0);
		let Some(window) = self.window() else {
			return center;
		};
		let point = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
		let inside = (0.0..size.width).contains(&point.x) && (0.0..size.height).contains(&point.y);

		if inside { point } else { center }
	}

	/// 今の一覧の結果だけを一度返す。中止した後に届いた前の一覧の応答は捨てる。
	fn close_share(
		&self,
		picker: &NSSharingServicePicker,
		result: Result<ServiceReply, DeviceError>,
	) {
		let current = self
			.ivars()
			.share
			.borrow_mut()
			.take_if(|item| std::ptr::eq(&*item.picker, picker));

		if let Some(sharing) = current {
			self.service_result(sharing.token, result);
		}
	}

	/// 中止した一覧を閉じる。閉じる方法のない古い macOS では、利用者が閉じるまで残る。
	pub fn cancel_share(&self, token: u64) {
		let sharing = self
			.ivars()
			.share
			.borrow_mut()
			.take_if(|item| item.token == token);

		if let Some(sharing) = sharing
			&& sharing.picker.respondsToSelector(sel!(close))
		{
			sharing.picker.close();
		}
	}
}

/// 文字とリンクを別々の値として並べる。リンクを読めなければ None。
fn share_items(content: &ShareContent) -> Option<Retained<NSArray>> {
	let mut items: Vec<Retained<AnyObject>> = Vec::new();

	if !content.text.is_empty() {
		items.push(NSString::from_str(&content.text).into());
	}

	if !content.url.is_empty() {
		items.push(NSURL::URLWithString(&NSString::from_str(&content.url))?.into());
	}

	Some(NSArray::from_retained_slice(&items))
}
