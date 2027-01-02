//! 撮影の小さな画面を開き、縮小した一枚だけを Engine に渡す。
//!
//! 主な機能
//! - カメラと利用目的の文の有無、許可の確認
//! - ウィンドウに付けたシートでのプレビュー、撮影、取り消し
//! - 縮小と向きの補正
//!
//! macOS には標準の撮影画面がないため、AVFoundation の映像をここで表示する。カメラは
//! シートを開いている間だけ動かし、写真はファイルに保存しない。

use ruvo_platform::msg;
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
	AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send, sel,
};
use objc2_app_kit::{NSBackingStoreType, NSButton, NSView, NSWindow, NSWindowStyleMask};
use objc2_av_foundation::{
	AVAuthorizationStatus, AVCaptureDevice, AVCaptureDeviceInput, AVCapturePhoto,
	AVCapturePhotoCaptureDelegate, AVCapturePhotoOutput, AVCapturePhotoSettings, AVCaptureSession,
	AVCaptureVideoPreviewLayer, AVLayerVideoGravityResizeAspect, AVMediaTypeVideo,
};
use objc2_foundation::{NSBundle, NSError, NSPoint, NSRect, NSSize, NSString};
use ruvo_host_apple::{callback, callback_or};
use ruvo_platform::{CameraFrame, DeviceError};

use super::picture::decode_within;
use super::view::HostView;

/// 映像を表示する大きさ。
const PREVIEW: NSSize = NSSize::new(640.0, 480.0);
/// 撮影結果の長辺の上限。Engine の上限と同じ値。
const MAX_SIDE: u16 = CameraFrame::MAX_SIDE as u16;
/// ボタンの大きさ。
const BUTTON: NSSize = NSSize::new(110.0, 32.0);
/// ボタンの周りの余白。
const MARGIN: f64 = 14.0;

type Reply = Result<CameraFrame, DeviceError>;

/// 別のスレッドからビューへ戻るための参照。中身にはメインスレッドでしか触れられない。
type Owner = Arc<MainThreadBound<Weak<HostView>>>;

/// 受け付けた撮影。結果を返すか、許可待ちの間に中止されるまで一件だけ持つ。
pub struct Capture {
	token: u64,
	/// シートを開くまでは空。
	screen: Option<Screen>,
}

/// 開いている撮影画面。
struct Screen {
	sheet: Retained<NSWindow>,
	take: Retained<NSButton>,
	/// ボタンは押したときの相手を弱く参照するので、ここで保持する。
	_target: Retained<SheetTarget>,
	output: Retained<AVCapturePhotoOutput>,
	camera: Camera,
	/// カメラの開始と停止は終わるまで戻らないので、順番に動くこのキューで行う。
	queue: DispatchRetained<DispatchQueue>,
}

/// 動かしているカメラと、写真の受け取り手。
#[derive(Clone)]
struct Camera {
	session: Retained<AVCaptureSession>,
	/// 撮影の途中で閉じても、カメラが止まるまでは受け取り手を残す。
	receiver: Retained<PhotoReceiver>,
}

// SAFETY: AVCaptureSession の開始、停止、状態の読み取りは、メイン以外の一つのキューで行うよう
// Apple が案内している。構成の変更は、キューに渡す前にメインスレッドで済ませる。
// PhotoReceiver は変更しない値だけを持ち、その値は Send と Sync を満たす。
unsafe impl Send for Camera {}

impl Camera {
	/// 開始し、動いているかを返す。キューの上で呼ぶ。
	fn start(&self) -> bool {
		// SAFETY: 構成は終わっている。同じキューで順番に呼ぶ。
		unsafe {
			self.session.startRunning();
			self.session.isRunning()
		}
	}

	/// 停止する。キューの上で呼ぶ。
	fn stop(self) {
		// SAFETY: 構成は終わっている。同じキューで順番に呼ぶ。
		unsafe { self.session.stopRunning() };
		// カメラが止まったので、受け取り手を手放せる。
		drop(self.receiver);
	}
}

ruvo_host_apple::guarded_class!(
	/// 撮影画面のボタンを受け取る。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Weak<HostView>]
	struct SheetTarget;

	/// ボタン。
	impl SheetTarget {
		/// 「撮影」を押した。
		#[unsafe(method(takePhoto:))]
		fn take_photo(&self, _sender: Option<&AnyObject>) {
			if let Some(view) = self.ivars().load() {
				view.take_photo();
			}
		}

		/// 「キャンセル」を押した。
		#[unsafe(method(cancelPhoto:))]
		fn cancel_photo(&self, _sender: Option<&AnyObject>) {
			if let Some(view) = self.ivars().load() {
				view.close_later(Err(DeviceError::Cancelled));
			}
		}
	}
);

impl SheetTarget {
	/// 作成する。ビューが先に破棄されていれば、以後の操作は捨てる。
	fn new(view: &HostView) -> Retained<Self> {
		let this = Self::alloc(view.mtm()).set_ivars(Weak::from_retained(&view.retain()));

		// SAFETY: NSObject の init の形と一致する。
		unsafe { msg_send![super(this), init] }
	}
}

/// 写真を返す先。
struct Destination {
	owner: Owner,
	token: u64,
}

ruvo_host_apple::guarded_class!(
	/// 撮影した写真を受け取る。AVFoundation が選んだスレッドで呼ばれる。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[ivars = Destination]
	struct PhotoReceiver;

	// SAFETY: 継承した NSObject が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for PhotoReceiver {}

	// SAFETY: 引数の型と順序は AVFoundation の宣言に合わせた。引数は呼び出しの間だけ借りる。
	unsafe impl AVCapturePhotoCaptureDelegate for PhotoReceiver {
		/// 写真ができたか、失敗した。画像の中身だけを複製してメインスレッドへ渡す。
		#[unsafe(method(captureOutput:didFinishProcessingPhoto:error:))]
		fn finished(
			&self,
			_output: &AVCapturePhotoOutput,
			photo: &AVCapturePhoto,
			error: Option<&NSError>,
		) {
			// 複製に失敗しても、撮影の結果は必ず返す。
			let data = callback(|| {
				if error.is_some() {
					return None;
				}

				// SAFETY: 呼び出しの間は有効な写真から、ファイルの形の複製を作るだけである。
				unsafe { photo.fileDataRepresentation() }.map(|data| data.to_vec())
			});
			let Destination { owner, token } = self.ivars();
			let token = *token;

			on_main(owner, move |view| view.receive_photo(token, data));
		}
	}
);

impl PhotoReceiver {
	/// 作成する。
	fn new(owner: Owner, token: u64) -> Retained<Self> {
		let this = Self::alloc().set_ivars(Destination { owner, token });

		// SAFETY: NSObject の init の形と一致する。
		unsafe { msg_send![super(this), init] }
	}
}

/// メインスレッドで処理をする。ビューがなくなっていれば何もしない。
fn on_main(owner: &Owner, action: impl FnOnce(&HostView) + Send + 'static) {
	let owner = owner.clone();

	DispatchQueue::main().exec_async(move || {
		callback(move || {
			let Some(mtm) = MainThreadMarker::new() else {
				return;
			};

			if let Some(view) = owner.get(mtm).load() {
				action(&view);
			}
		});
	});
}

/// 使うカメラを返す。利用目的の文がないか、カメラがなければ `None`。
///
/// 文のないアプリでカメラを使うと OS がアプリを終了させるため、先に確かめる。
fn device() -> Option<Retained<AVCaptureDevice>> {
	NSBundle::mainBundle()
		.objectForInfoDictionaryKey(&NSString::from_str("NSCameraUsageDescription"))?;

	// SAFETY: 定数の参照は AVFoundation が用意し、変更されない。照会は許可を求めない。
	unsafe { AVCaptureDevice::defaultDeviceWithMediaType(AVMediaTypeVideo?) }
}

/// 撮影できるかを返す。許可は求めない。
pub fn available() -> bool {
	device().is_some()
}

/// カメラの映像を写真の出力につなぐ。開けなければ `None`。
fn configure(
	device: &AVCaptureDevice,
) -> Option<(Retained<AVCaptureSession>, Retained<AVCapturePhotoOutput>)> {
	// SAFETY: 加えられることを確かめてから加える。まだ動かしておらず、ほかのスレッドも使わない。
	unsafe {
		let session = AVCaptureSession::new();
		let input = AVCaptureDeviceInput::deviceInputWithDevice_error(device).ok()?;
		let output = AVCapturePhotoOutput::new();

		if !session.canAddInput(&input) {
			return None;
		}

		session.addInput(&input);

		if !session.canAddOutput(&output) {
			return None;
		}

		session.addOutput(&output);
		Some((session, output))
	}
}

/// 写真を縮小し、向きを直した画素にする。
fn shrink(data: &[u8]) -> Reply {
	let picture = decode_within(data, MAX_SIDE).ok_or(DeviceError::Corrupt)?;

	CameraFrame::new(picture.width.into(), picture.height.into(), picture.pixels)
}

impl HostView {
	/// 撮影の依頼に応じる。前の撮影が残っていれば断る。
	///
	/// シートを開くと、ウィンドウがその場でキー入力の対象から外れて Engine に伝わる。依頼の
	/// 反映の途中で行うと、古い依頼を後から重ねてしまうので、いまの処理が終わった後で行う。
	pub fn open_camera(&self, token: u64) {
		let mut capture = self.ivars().capture.borrow_mut();
		let is_busy = capture.is_some();

		if !is_busy {
			*capture = Some(Capture {
				token,
				screen: None,
			});
		}

		drop(capture);
		self.timer(0.0, move |view| {
			if is_busy {
				view.reply_capture(token, Err(DeviceError::Busy));
			} else {
				view.begin_camera(token);
			}
		});
	}

	/// 結果の受け取りを中止した撮影を、まだ画面を開いていない場合だけ取り下げる。
	pub fn cancel_camera(&self, token: u64) {
		if self.is_opening(token) {
			self.ivars().capture.take();
		}
	}

	/// 終了の前にカメラを止め、結果を返さずに画面を閉じる。
	pub fn abandon_camera(&self) {
		self.dismiss_camera();
	}

	/// その依頼が、まだ画面を開かずに待っているかを返す。
	fn is_opening(&self, token: u64) -> bool {
		self.ivars()
			.capture
			.borrow()
			.as_ref()
			.is_some_and(|capture| capture.token == token && capture.screen.is_none())
	}

	/// その依頼の画面を開いているかを返す。
	fn is_open(&self, token: u64) -> bool {
		self.ivars()
			.capture
			.borrow()
			.as_ref()
			.is_some_and(|capture| capture.token == token && capture.screen.is_some())
	}

	/// 許可を確かめ、決まっていなければ求める。
	fn begin_camera(&self, token: u64) {
		if !self.is_opening(token) {
			return;
		}

		// SAFETY: 定数の参照は AVFoundation が用意し、変更されない。
		let video = unsafe { AVMediaTypeVideo };
		let (Some(video), true) = (video, available()) else {
			return self.close_camera(Err(DeviceError::Unavailable));
		};
		// SAFETY: 許可の状態を読むだけである。
		let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(video) };

		match status {
			AVAuthorizationStatus::Authorized => self.show_camera(token),
			AVAuthorizationStatus::NotDetermined => self.ask_camera(token),
			_ => self.close_camera(Err(DeviceError::Denied)),
		}
	}

	/// カメラの許可を求める。返答は任意のスレッドに届くので、メインスレッドへ戻す。
	fn ask_camera(&self, token: u64) {
		let owner = self.owner();
		let block = RcBlock::new(move |granted: Bool| {
			let granted = granted.as_bool();

			callback(|| {
				on_main(&owner, move |view| {
					if !view.is_opening(token) {
						return;
					}

					if granted {
						view.show_camera(token);
					} else {
						view.close_camera(Err(DeviceError::Denied));
					}
				});
			});
		});

		// SAFETY: 定数の参照は変更されない。block が別スレッドへ渡すのは、メインスレッドでしか
		// 中身に触れられない MainThreadBound と番号だけである。
		unsafe {
			if let Some(video) = AVMediaTypeVideo {
				AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &block);
			}
		}
	}

	/// カメラを用意し、ウィンドウに付けたシートで映像を見せる。
	fn show_camera(&self, token: u64) {
		let Some(window) = self.window() else {
			return self.close_camera(Err(DeviceError::Unavailable));
		};

		if window.attachedSheet().is_some() {
			return self.close_camera(Err(DeviceError::Busy));
		}

		let Some(device) = device() else {
			return self.close_camera(Err(DeviceError::Unavailable));
		};
		let Some((session, output)) = configure(&device) else {
			return self.close_camera(Err(DeviceError::Io));
		};
		let target = SheetTarget::new(self);
		let (sheet, take) = self.camera_sheet(&session, &target);
		let camera = Camera {
			session,
			receiver: PhotoReceiver::new(self.owner(), token),
		};
		let queue = DispatchQueue::new("dev.ruvo.camera", None);
		let starting = camera.clone();
		let owner = self.owner();

		self.ivars().capture.replace(Some(Capture {
			token,
			screen: Some(Screen {
				sheet: sheet.clone(),
				take,
				_target: target,
				output,
				camera,
				queue: queue.clone(),
			}),
		}));
		window.beginSheet_completionHandler(&sheet, None);
		queue.exec_async(move || {
			// 開始の途中で失敗したら、動かなかったものとして画面を閉じる。
			let is_running = callback(|| starting.start());

			callback(|| on_main(&owner, move |view| view.camera_started(token, is_running)));
		});
	}

	/// 映像と二つのボタンを並べたシートを作る。「撮影」はカメラが動くまで押せない。
	fn camera_sheet(
		&self,
		session: &AVCaptureSession,
		target: &SheetTarget,
	) -> (Retained<NSWindow>, Retained<NSButton>) {
		let mtm = self.mtm();
		let bar = BUTTON.height + MARGIN * 2.0;
		let size = NSSize::new(PREVIEW.width, PREVIEW.height + bar);
		// SAFETY: 大きさは有限の正の値である。
		let sheet = unsafe {
			NSWindow::initWithContentRect_styleMask_backing_defer(
				NSWindow::alloc(mtm),
				NSRect::new(NSPoint::ZERO, size),
				NSWindowStyleMask::Titled,
				NSBackingStoreType::Buffered,
				false,
			)
		};

		// SAFETY: 閉じたときの解放を止める。Retained が所有しており、二重に解放しないためである。
		unsafe { sheet.setReleasedWhenClosed(false) };

		let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, size));
		let preview = NSView::initWithFrame(
			NSView::alloc(mtm),
			NSRect::new(NSPoint::new(0.0, bar), PREVIEW),
		);
		// SAFETY: session はレイヤーが保持する。定数の参照は変更されない。
		let layer = unsafe {
			let layer = AVCaptureVideoPreviewLayer::layerWithSession(session);

			if let Some(gravity) = AVLayerVideoGravityResizeAspect {
				layer.setVideoGravity(gravity);
			}

			layer
		};

		preview.setLayer(Some(&layer));
		preview.setWantsLayer(true);
		content.addSubview(&preview);

		let object: &AnyObject = target;
		let right = size.width - MARGIN - BUTTON.width;
		let place = |button: &NSButton, x: f64| {
			button.setFrame(NSRect::new(NSPoint::new(x, MARGIN), BUTTON));
			content.addSubview(button);
		};
		// SAFETY: どちらも SheetTarget にある、送り主を1つ受け取るメソッドである。
		let (take, cancel) = unsafe {
			(
				NSButton::buttonWithTitle_target_action(
					&NSString::from_str(if super::prefers_japanese() {
						msg!("camera.shoot")
					} else {
						"Take Photo"
					}),
					Some(object),
					Some(sel!(takePhoto:)),
					mtm,
				),
				NSButton::buttonWithTitle_target_action(
					&NSString::from_str(if super::prefers_japanese() {
						msg!("camera.cancel")
					} else {
						"Cancel"
					}),
					Some(object),
					Some(sel!(cancelPhoto:)),
					mtm,
				),
			)
		};

		// Return で撮影し、Escape で取り消す。
		take.setKeyEquivalent(&NSString::from_str("\r"));
		take.setEnabled(false);
		cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
		place(&take, right);
		place(&cancel, right - MARGIN - BUTTON.width);
		sheet.setContentView(Some(&content));
		(sheet, take)
	}

	/// カメラが動き始めたか、動かせなかった。
	fn camera_started(&self, token: u64, is_running: bool) {
		if !self.is_open(token) {
			return;
		}

		if !is_running {
			return self.close_camera(Err(DeviceError::Io));
		}

		if let Some(Capture {
			screen: Some(screen),
			..
		}) = &*self.ivars().capture.borrow()
		{
			screen.take.setEnabled(true);
		}
	}

	/// 写真を一枚撮る。結果は PhotoReceiver に届く。
	fn take_photo(&self) {
		let Some((take, output, receiver)) = self
			.ivars()
			.capture
			.borrow()
			.as_ref()
			.and_then(|capture| capture.screen.as_ref())
			.map(|screen| {
				(
					screen.take.clone(),
					screen.output.clone(),
					screen.camera.receiver.clone(),
				)
			})
		else {
			return;
		};

		// 二度押しで続けて撮らない。
		take.setEnabled(false);

		// SAFETY: 定数の参照は変更されない。状態を読むだけである。
		let is_ready = unsafe {
			AVMediaTypeVideo
				.and_then(|video| output.connectionWithMediaType(video))
				.is_some_and(|connection| connection.isEnabled() && connection.isActive())
		};

		// カメラを外した後に撮ると例外になるので、先に確かめる。
		if !is_ready {
			return self.close_later(Err(DeviceError::Io));
		}

		// SAFETY: 有効な接続があり、設定は毎回新しく作る。受け取り手は必要なメソッドを実装し、
		// カメラが止まるまで Camera が保持する。
		unsafe {
			output.capturePhotoWithSettings_delegate(
				&AVCapturePhotoSettings::photoSettings(),
				ProtocolObject::from_ref(&*receiver),
			);
		}
	}

	/// 届いた写真を縮小して返す。画面を閉じた後に届いたものは捨てる。
	fn receive_photo(&self, token: u64, data: Option<Vec<u8>>) {
		if !self.is_open(token) {
			return;
		}

		let result = callback_or(
			|| data.ok_or(DeviceError::Io).and_then(|data| shrink(&data)),
			|| Err(DeviceError::Corrupt),
		);

		self.close_camera(result);
	}

	/// ボタンの処理が終わってから閉じる。
	///
	/// 閉じるとシートとボタンの相手を手放すので、AppKit がボタンを扱っている間には閉じない。
	fn close_later(&self, result: Reply) {
		let result = std::cell::Cell::new(Some(result));

		self.timer(0.0, move |view| {
			if let Some(result) = result.take() {
				view.close_camera(result);
			}
		});
	}

	/// 画面を閉じて結果を返す。同じ撮影の二度目の返答は捨てる。
	fn close_camera(&self, result: Reply) {
		if let Some(token) = self.dismiss_camera() {
			self.reply_capture(token, result);
		}
	}

	/// 撮影を終える。画面があれば閉じてカメラを止め、依頼の番号を返す。
	fn dismiss_camera(&self) -> Option<u64> {
		let Capture { token, screen } = self.ivars().capture.take()?;

		if let Some(screen) = screen {
			let camera = screen.camera;

			screen
				.queue
				.exec_async(move || callback(move || camera.stop()));

			if let Some(window) = self.window() {
				window.endSheet(&screen.sheet);
			}

			screen.sheet.orderOut(None);
		}

		Some(token)
	}

	/// 結果を Engine に返す。
	fn reply_capture(&self, token: u64, result: Reply) {
		self.drive(move |host| host.engine.complete_capture(token, result));
	}

	/// 別のスレッドへ渡せる、このビューへの弱い参照を作る。
	fn owner(&self) -> Owner {
		let view = Weak::from_retained(&self.retain());

		Arc::new(MainThreadBound::new(view, self.mtm()))
	}
}
