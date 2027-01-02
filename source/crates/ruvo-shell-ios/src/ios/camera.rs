//! 標準の撮影画面を開き、縮小した一枚だけを Engine に渡す。
//!
//! 主な機能
//! - カメラの許可の確認。カメラのない端末では、OS の写真選択を開く
//! - 撮影、選択、取り消しの受け取り
//! - 縮小と向きの補正
//!
//! 写真選択は OS の別プロセスで動き、利用者が選んだ一枚だけが届く。写真全体への許可は求めない。

use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeVideo};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSBundle, NSDictionary, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
	UIAdaptivePresentationControllerDelegate, UIImage, UIImagePickerController as Picker,
	UIImagePickerControllerDelegate, UIImagePickerControllerInfoKey,
	UIImagePickerControllerOriginalImage, UIImagePickerControllerSourceType as Source,
	UIModalPresentationStyle, UINavigationControllerDelegate, UIPopoverArrowDirection,
	UIPopoverPresentationControllerDelegate, UIPresentationController, UITraitEnvironment,
	UIUserInterfaceIdiom,
};
use ruvo_platform::{CameraFrame, DeviceError};
use ruvo_shell_ios::capture::fit;

use super::controller::RootController;
use super::picture;

type Reply = Result<CameraFrame, DeviceError>;

/// 受け付けた撮影。結果を返すか、許可待ちの間に中止されるまで一件だけ持つ。
pub struct Capture {
	token: u64,
	/// 画面を開くまでは空。
	screen: Option<Screen>,
}

/// 開いている OS の画面。picker は delegate を弱参照するので、ここで保持する。
struct Screen {
	picker: Retained<Picker>,
	_delegate: Retained<PickerDelegate>,
}

ruvo_host_apple::guarded_class!(
	/// 撮影画面の返答を、画面を閉じる処理へ渡す。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Weak<RootController>]
	struct PickerDelegate;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for PickerDelegate {}

	// SAFETY: 任意実装のメソッドだけを持つプロトコルで、どれも実装しない。
	unsafe impl UINavigationControllerDelegate for PickerDelegate {}

	// SAFETY: 引数の型と順序は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UIImagePickerControllerDelegate for PickerDelegate {
		/// 撮影か選択が済んだ。画像以外の情報（位置、ファイルの場所など）は読まない。
		#[unsafe(method(imagePickerController:didFinishPickingMediaWithInfo:))]
		fn picked(
			&self,
			_picker: &Picker,
			info: &NSDictionary<UIImagePickerControllerInfoKey, AnyObject>,
		) {
			// SAFETY: 定数の参照は UIKit が用意し、変更されない。
			let key = unsafe { UIImagePickerControllerOriginalImage };
			let result = info
				.objectForKey(key)
				.and_then(|value| value.downcast::<UIImage>().ok())
				.ok_or(DeviceError::Corrupt)
				.and_then(|image| shrink(&image));
			self.finish(result);
		}

		/// 利用者が取り消した。
		#[unsafe(method(imagePickerControllerDidCancel:))]
		fn cancelled(&self, _picker: &Picker) {
			self.finish(Err(DeviceError::Cancelled));
		}
	}

	// SAFETY: 引数の型は UIKit の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl UIAdaptivePresentationControllerDelegate for PickerDelegate {
		/// 吹き出しの外を押すか、下へ払って閉じた。取り消しの通知は別に届かない。
		#[unsafe(method(presentationControllerDidDismiss:))]
		fn dismissed(&self, _presentation: &UIPresentationController) {
			let controller = self.ivars().load();

			self.finish(Err(DeviceError::Cancelled));

			if let Some(controller) = controller {
				controller.restore_input();
			}
		}
	}

	// SAFETY: 任意実装のメソッドだけを持つプロトコルで、どれも実装しない。
	unsafe impl UIPopoverPresentationControllerDelegate for PickerDelegate {}
);

impl PickerDelegate {
	/// 作成する。画面が先に破棄されていれば、以後の返答は捨てる。
	fn new(controller: &RootController) -> Retained<Self> {
		let this =
			Self::alloc(controller.mtm()).set_ivars(Weak::from_retained(&controller.retain()));

		// SAFETY: NSObject の init の形と一致する。
		unsafe { msg_send![super(this), init] }
	}

	/// 画面がまだあれば結果を渡す。
	fn finish(&self, result: Reply) {
		if let Some(controller) = self.ivars().load() {
			controller.close_camera(result);
		}
	}
}

/// 使う画面を選ぶ。どちらも使えなければ `None`。
///
/// 利用目的の文がないアプリでカメラを開くと OS がアプリを終了させるため、先に確かめる。
/// 写真選択の指定は将来の OS で廃止される予定だが、カメラと同じ画面と返答で扱え、
/// 対象の iOS 15 以降で使える。廃止されたら `None` になる。
#[allow(deprecated)]
pub fn source() -> Option<Source> {
	let mtm = MainThreadMarker::new()?;
	let available = |source| Picker::isSourceTypeAvailable(source, mtm);
	let explained = NSBundle::mainBundle()
		.objectForInfoDictionaryKey(&NSString::from_str("NSCameraUsageDescription"))
		.is_some();

	if explained && available(Source::Camera) {
		return Some(Source::Camera);
	}

	available(Source::PhotoLibrary).then_some(Source::PhotoLibrary)
}

/// 向きを直し、長辺を上限以下にした画素を作る。元の画像はすぐに手放す。
fn shrink(image: &UIImage) -> Reply {
	// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
	let (size, scale) = unsafe { (image.size(), image.scale()) };
	let (width, height) = fit(
		size.width * scale,
		size.height * scale,
		CameraFrame::MAX_SIDE,
	)
	.ok_or(DeviceError::TooLarge)?;

	// 元の大きさで展開せずに縮小する。
	let small = image
		.imageByPreparingThumbnailOfSize(CGSize::new(width.into(), height.into()))
		.ok_or(DeviceError::Corrupt)?;

	let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];

	picture::draw(&small, &mut pixels, width, height).map_err(|_| DeviceError::Io)?;
	CameraFrame::new(width.into(), height.into(), pixels)
}

impl RootController {
	/// 撮影の依頼に応じる。前の画面が残っていれば断る。
	pub fn open_camera(&self, token: u64) {
		if self.ivars().capture.borrow().is_some() || self.presentedViewController().is_some() {
			return self.reply_capture(token, Err(DeviceError::Busy));
		}

		let Some(source) = source() else {
			return self.reply_capture(token, Err(DeviceError::Unavailable));
		};
		let waiting = Capture {
			token,
			screen: None,
		};

		*self.ivars().capture.borrow_mut() = Some(waiting);

		// 写真選択は、利用者が選んだものだけを渡すので許可が要らない。
		if source != Source::Camera {
			return self.show_picker(token, source);
		}

		// SAFETY: 定数の参照は AVFoundation が用意し、変更されない。
		let Some(video) = (unsafe { AVMediaTypeVideo }) else {
			return self.close_camera(Err(DeviceError::Unavailable));
		};

		// SAFETY: 許可を照会できる映像の種類を渡している。
		match unsafe { AVCaptureDevice::authorizationStatusForMediaType(video) } {
			AVAuthorizationStatus::Authorized => self.show_picker(token, source),
			AVAuthorizationStatus::NotDetermined => self.ask_camera(token),
			_ => self.close_camera(Err(DeviceError::Denied)),
		}
	}

	/// カメラの許可を求める。返答は任意のスレッドに届くので、メインスレッドへ戻す。
	fn ask_camera(&self, token: u64) {
		let controller = Weak::from_retained(&self.retain());
		let controller = Arc::new(MainThreadBound::new(controller, self.mtm()));
		let block = RcBlock::new(move |granted: Bool| {
			let controller = controller.clone();

			DispatchQueue::main().exec_async(move || {
				ruvo_host_apple::callback(|| {
					let Some(mtm) = MainThreadMarker::new() else {
						return;
					};

					if let Some(controller) = controller.get(mtm).load() {
						controller.camera_answered(token, granted.as_bool());
					}
				});
			});
		});

		// SAFETY: 定数の参照は変更されない。block が別スレッドへ渡すのは、メインスレッドでしか
		// 中身に触れられない MainThreadBound だけである。
		unsafe {
			if let Some(video) = AVMediaTypeVideo {
				AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &block);
			}
		}
	}

	/// 許可の返答を受ける。待つ間に中止された依頼では何も開かない。
	fn camera_answered(&self, token: u64, granted: bool) {
		if !self.is_capturing(token) {
			return;
		}

		if granted {
			self.show_picker(token, Source::Camera);
		} else {
			self.close_camera(Err(DeviceError::Denied));
		}
	}

	/// 画面全体に開く。iPad の写真選択だけは、UIKit の決まりに従って吹き出しで開く。
	fn show_picker(&self, token: u64, source: Source) {
		let picker = Picker::new(self.mtm());

		picker.setSourceType(source);

		let delegate = PickerDelegate::new(self);
		let object: &AnyObject = &delegate;

		// SAFETY: PickerDelegate は、求められる2つのプロトコルを実装している。
		// picker は弱参照し、Screen が picker と同じ間だけ保持する。
		unsafe { picker.setDelegate(Some(object)) };

		// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
		let idiom = unsafe { self.traitCollection().userInterfaceIdiom() };
		let is_pad = idiom == UIUserInterfaceIdiom::Pad;

		if is_pad && source != Source::Camera {
			self.place_popover(&picker, &delegate);
		} else {
			picker.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
		}

		*self.ivars().capture.borrow_mut() = Some(Capture {
			token,
			screen: Some(Screen {
				picker: picker.clone(),
				_delegate: delegate,
			}),
		});
		self.presentViewController_animated_completion(&picker, true, None);
	}

	/// 吹き出しを画面の中央に置き、外側を押して閉じたことも受け取る。
	fn place_popover(&self, picker: &Picker, delegate: &PickerDelegate) {
		picker.setModalPresentationStyle(UIModalPresentationStyle::Popover);

		let Some(popover) = picker.popoverPresentationController() else {
			return;
		};
		let view = self.text_view();
		let size = view.bounds().size;
		let center = CGPoint::new(size.width / 2.0, size.height / 2.0);

		popover.setSourceView(Some(view));
		popover.setSourceRect(CGRect::new(center, CGSize::new(1.0, 1.0)));
		popover.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
		// SAFETY: UIKit は弱参照し、Screen が picker と同じ間だけ保持する。
		unsafe { popover.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
	}

	/// 画面を閉じて結果を返す。同じ撮影の二度目の返答は捨てる。
	fn close_camera(&self, result: Reply) {
		let Some(capture) = self.ivars().capture.take() else {
			return;
		};

		if let Some(screen) = capture.screen {
			// 吹き出しでは下の画面が消えず、viewDidAppear が届かないため、ここで入力先を返す。
			let controller = Weak::from_retained(&self.retain());
			let restore = RcBlock::new(move || {
				ruvo_host_apple::callback(|| {
					if let Some(controller) = controller.load() {
						controller.restore_input();
					}
				});
			});

			screen
				.picker
				.dismissViewControllerAnimated_completion(true, Some(&restore));
		}

		self.reply_capture(capture.token, result);
	}

	/// 許可待ちの撮影をやめる。開いた画面は利用者が閉じ、結果は Engine が捨てる。
	pub fn cancel_camera(&self, token: u64) {
		self.ivars()
			.capture
			.borrow_mut()
			.take_if(|capture| capture.token == token && capture.screen.is_none());
	}

	/// 画面の破棄に合わせて閉じる。結果は返さない。
	pub fn abandon_camera(&self) {
		if let Some(screen) = self.ivars().capture.take().and_then(|item| item.screen) {
			screen
				.picker
				.dismissViewControllerAnimated_completion(false, None);
		}
	}

	/// 指定した撮影がまだ続いているかを返す。
	fn is_capturing(&self, token: u64) -> bool {
		let capture = self.ivars().capture.borrow();

		capture.as_ref().is_some_and(|item| item.token == token)
	}

	/// 結果を Engine に渡す。
	fn reply_capture(&self, token: u64, result: Reply) {
		self.drive(move |host| host.engine.complete_capture(token, result));
	}
}
