//! iOS の書類を選ぶ画面を開き、結果を Engine に返す。

use std::path::PathBuf;

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
#[allow(deprecated)]
use objc2_ui_kit::{
	UIDocumentPickerDelegate, UIDocumentPickerMode, UIDocumentPickerViewController,
};
use ruvo_platform::{DeviceError, PickKind, ServiceReply};
use ruvo_services_apple::files;

use super::controller::RootController;

/// 開いている画面。代理は弱く参照されるので、一緒に持つ。
pub struct Picking {
	token: u64,
	screen: Retained<UIDocumentPickerViewController>,
	/// 書き出しのために置いた一時ファイル。
	export: Option<PathBuf>,
	_delegate: Retained<PickerDelegate>,
}

/// 結果の届け先。
struct Target {
	controller: Weak<RootController>,
}

ruvo_host_apple::guarded_class!(
	/// 選んだか閉じたかを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Target]
	struct PickerDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for PickerDelegate {}

	// SAFETY: 引数の型と順序は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UIDocumentPickerDelegate for PickerDelegate {
		/// 選んだ先を渡す。
		#[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
		fn picked(&self, screen: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
			if let Some(controller) = self.ivars().controller.load() {
				let path = urls
					.firstObject()
					.and_then(|url| url.path())
					.map(|path| PathBuf::from(path.to_string()));

				controller.close_picker(screen, Some(path));
			}
		}

		/// 選ばずに閉じた。
		#[unsafe(method(documentPickerWasCancelled:))]
		fn cancelled(&self, screen: &UIDocumentPickerViewController) {
			if let Some(controller) = self.ivars().controller.load() {
				controller.close_picker(screen, None);
			}
		}
	}
);

impl RootController {
	/// 写しを受け取る形で、一件を選ぶ画面を開く。
	#[allow(deprecated)]
	pub fn open_picker(&self, token: u64, kind: PickKind) {
		let kind = match kind {
			PickKind::Any => "public.item",
			PickKind::Image => "public.image",
			PickKind::Text => "public.text",
		};
		let types = NSArray::from_retained_slice(&[NSString::from_str(kind)]);
		let screen = UIDocumentPickerViewController::initWithDocumentTypes_inMode(
			UIDocumentPickerViewController::alloc(self.mtm()),
			&types,
			UIDocumentPickerMode::Import,
		);

		self.present_picker(token, screen, None);
	}

	/// 一時ファイルに置いてから、利用者が選ぶ場所に写す。
	pub fn open_export(&self, token: u64, name: &str, data: &[u8]) {
		let path = match files::temporary(token, name, data) {
			Ok(path) => path,
			Err(error) => return self.service_result(token, Err(error)),
		};
		let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
		let screen = UIDocumentPickerViewController::initForExportingURLs_asCopy(
			UIDocumentPickerViewController::alloc(self.mtm()),
			&NSArray::from_retained_slice(&[url]),
			true,
		);

		self.present_picker(token, screen, Some(path));
	}

	/// ほかの画面が出ていれば断る。
	fn present_picker(
		&self,
		token: u64,
		screen: Retained<UIDocumentPickerViewController>,
		export: Option<PathBuf>,
	) {
		if self.ivars().picker.borrow().is_some() || self.presentedViewController().is_some() {
			if let Some(path) = &export {
				files::discard(path);
			}

			return self.service_result(token, Err(DeviceError::Busy));
		}

		let delegate = PickerDelegate::alloc(self.mtm()).set_ivars(Target {
			controller: Weak::from_retained(&self.retain()),
		});
		// SAFETY: NSObject の init の形と一致する。
		let delegate: Retained<PickerDelegate> = unsafe { msg_send![super(delegate), init] };

		screen.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
		*self.ivars().picker.borrow_mut() = Some(Picking {
			token,
			screen: screen.clone(),
			export,
			_delegate: delegate,
		});
		self.presentViewController_animated_completion(&screen, true, None);
	}

	/// 今の画面の結果だけを一度返す。`picked` が None なら取り消し。
	fn close_picker(
		&self,
		screen: &UIDocumentPickerViewController,
		picked: Option<Option<PathBuf>>,
	) {
		let current = self
			.ivars()
			.picker
			.borrow_mut()
			.take_if(|item| std::ptr::eq(&*item.screen, screen));
		let Some(picking) = current else {
			return;
		};
		let result = match (&picking.export, picked) {
			(_, None) => Err(DeviceError::Cancelled),
			(Some(_), Some(_)) => Ok(ServiceReply::Done),
			(None, Some(Some(path))) => {
				let result = files::read(&path);

				// 受け取った写しは残さない。消せなくても OS が片付ける。
				let _ = std::fs::remove_file(&path);

				result
			}
			(None, Some(None)) => Err(DeviceError::Io),
		};

		if let Some(path) = &picking.export {
			files::discard(path);
		}

		self.restore_input();
		self.service_result(picking.token, result);
	}

	/// 画面の破棄に合わせて手放す。結果は返さない。
	pub fn abandon_picker(&self) {
		if let Some(picking) = self.ivars().picker.take() {
			picking
				.screen
				.dismissViewControllerAnimated_completion(false, None);

			if let Some(path) = &picking.export {
				files::discard(path);
			}
		}
	}

	/// 中止した画面を閉じる。結果は Engine が既に捨てている。
	pub fn cancel_picker(&self, token: u64) {
		let current = self
			.ivars()
			.picker
			.borrow_mut()
			.take_if(|item| item.token == token);

		if let Some(picking) = current {
			picking
				.screen
				.dismissViewControllerAnimated_completion(true, None);

			if let Some(path) = &picking.export {
				files::discard(path);
			}

			self.restore_input();
		}
	}
}
