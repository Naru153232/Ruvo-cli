//! Engine の処理が終わった後に、依頼を UIKit へ反映する。
//!
//! 主な機能
//! - 次の描画と、指定時刻の呼び出しの予約
//! - キーボードの表示と、IME への変更の通知

use std::ptr::NonNull;

use block2::RcBlock;
#[cfg(feature = "haptics")]
use objc2::MainThreadOnly;
use objc2::rc::Weak;
use objc2::{DefinedClass, Message};
use objc2_foundation::NSTimer;
#[cfg(feature = "haptics")]
use objc2_ui_kit::{
	UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator,
	UINotificationFeedbackType, UISelectionFeedbackGenerator,
};
use ruvo_platform::{Event, Lifecycle, Platform, Time};

use super::controller::RootController;
use super::host::Host;

impl RootController {
	/// Engine に処理をさせ、その間に出た依頼を反映する。Engine がなければ何もしない。
	pub fn drive(&self, action: impl FnOnce(&mut Host)) {
		let (requests, back) = {
			let mut host = self.ivars().host.borrow_mut();
			let Some(host) = host.as_mut() else {
				return;
			};

			action(host);
			host.deliver_images();
			let active = self.ivars().lifecycle.get() == Lifecycle::Active;
			let back = if active {
				host.engine.swipe_target()
			} else {
				None
			};

			(host.take_requests(active), back)
		};

		// ここからは UIKit が Engine を読み返してもよい。
		self.sync_back(back);

		let changed = requests.overlays.is_some();
		let mut sheet = None;
		let leaving = requests.overlays.map(|mut list| {
			sheet = super::sheet::take(&mut list);
			self.apply_overlays(list)
		});

		if changed {
			self.sync_sheet(sheet);
		}

		if let Some(time) = requests.wake {
			self.schedule_wake(time);
		}

		if let Some(input) = requests.text_input {
			self.text_view().set_input(input);

			if input.is_none() && !self.ivars().typing.get() {
				// 物理キーボードの入力を受け続ける。
				self.becomeFirstResponder();
			}
		}

		if requests.text_changed {
			self.text_view().notify_changed();
		}

		if let Some(selection) = requests.selection {
			self.show_selection(selection);
		}

		#[cfg(feature = "haptics")]
		if let Some(impact) = requests.impact {
			self.play_impact(impact);
		}

		if let Some(result) = requests.update {
			self.text_view()
				.set_status(result.as_ref().err().map(String::as_str));
		}

		if requests.frame {
			self.request_frame();
		}

		self.decode_images(requests.encoded);

		if let Some(options) = requests.screen {
			self.ivars().screen.set(options);
		}

		if changed {
			self.leave_overlays(leaving);
		}

		// OS の機能はその場で返答し、この関数を入れ子で呼ぶことがある。先に反映すると、
		// 返答の後に出た新しい予約や入力先を、ここにある古い依頼で上書きしてしまう。
		#[cfg(feature = "notifications")]
		if let Some(request) = requests.notification {
			ruvo_notifications_apple::start(
				self,
				request,
				|view| view.ivars().lifecycle.get() == Lifecycle::Active,
				Self::notification_result,
			);
		}

		#[cfg(feature = "location")]
		if let Some(token) = requests.location {
			self.start_location(token);
		}

		#[cfg(feature = "camera")]
		{
			if let Some(token) = requests.capture_cancelled {
				self.cancel_camera(token);
			}

			if let Some(token) = requests.capture {
				self.open_camera(token);
			}
		}

		self.apply_screen();

		for id in requests.closed_dialogs {
			self.close_dialog(id);
		}

		for request in &requests.dialogs {
			self.open_dialog(request);
		}

		#[cfg(feature = "services")]
		ruvo_services_apple::apply_services!(self, requests.services);
	}

	/// OS 固有の機能を Swift のライブラリに渡す。画面は弱参照で借り、閉じた画面を生かさない。
	#[cfg(feature = "native")]
	fn start_native(&self, token: u64, call: ruvo_platform::NativeCall) {
		let screen = Weak::from_retained(&self.retain());
		let started = ruvo_native_apple::start(token, call, move |reply| {
			if let Some(screen) = screen.load() {
				screen.service_result(token, reply);
			}
		});

		if let Err(error) = started {
			self.service_result(token, Err(error));
		}
	}

	/// 結果を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "services")]
	pub(super) fn service_result(&self, token: u64, result: ruvo_services_apple::Reply) {
		self.drive(|host| host.engine.complete_service(token, result));
	}

	/// 非同期の返答を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "notifications")]
	fn notification_result(
		&self,
		token: u64,
		result: Result<ruvo_platform::NotificationOutcome, ruvo_platform::DeviceError>,
	) {
		self.drive(|host| host.engine.complete_notification(token, result));
	}

	/// 位置を一度だけ求め、結果を Engine に返す。始められなければ、その理由を返す。
	#[cfg(feature = "location")]
	fn start_location(&self, token: u64) {
		let started = ruvo_location_apple::start(self, token, Self::location_result);

		if let Err(error) = started {
			self.location_result(token, Err(error));
		}
	}

	/// 位置の結果を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "location")]
	fn location_result(
		&self,
		token: u64,
		result: Result<ruvo_platform::LocationFix, ruvo_platform::DeviceError>,
	) {
		self.drive(|host| host.engine.complete_location(token, result));
	}

	/// 現在のビューに結び付けた短いフィードバックを使い、OS の設定に従う。
	#[cfg(feature = "haptics")]
	fn play_impact(&self, impact: ruvo_platform::Impact) {
		use ruvo_platform::Impact;
		let style = match impact {
			Impact::Light => UIImpactFeedbackStyle::Light,
			Impact::Medium => UIImpactFeedbackStyle::Medium,
			Impact::Heavy => UIImpactFeedbackStyle::Heavy,
			Impact::Selection => {
				return UISelectionFeedbackGenerator::new(self.mtm()).selectionChanged();
			}
			Impact::Success => return self.play_notification(UINotificationFeedbackType::Success),
			Impact::Warning => return self.play_notification(UINotificationFeedbackType::Warning),
			Impact::Error => return self.play_notification(UINotificationFeedbackType::Error),
		};
		let generator = if objc2::available!(ios = 17.5, ..) {
			UIImpactFeedbackGenerator::feedbackGeneratorWithStyle_forView(style, self.text_view())
		} else {
			// iOS 15 から 17.4 まではビューを指定する API がない。
			#[allow(deprecated)]
			UIImpactFeedbackGenerator::initWithStyle(
				UIImpactFeedbackGenerator::alloc(self.mtm()),
				style,
			)
		};

		generator.impactOccurred();
	}

	/// 成功、注意、失敗を表すフィードバックを出す。
	#[cfg(feature = "haptics")]
	fn play_notification(&self, kind: UINotificationFeedbackType) {
		UINotificationFeedbackGenerator::new(self.mtm()).notificationOccurred(kind);
	}

	/// イベントを1つ Engine に渡す。
	pub fn send(&self, event: Event) {
		self.drive(|host| {
			host.engine.handle(event);
		});
	}

	/// 次の画面更新で描く。背面では描かず、前面に戻ったときに描く。
	pub fn request_frame(&self) {
		if self.ivars().lifecycle.get() == Lifecycle::Background {
			return;
		}

		if let Some(link) = &*self.ivars().display_link.borrow() {
			link.setPaused(false);
		}
	}

	/// 指定した時刻に Engine を起こす。前の予約は取り消す。
	fn schedule_wake(&self, time: Option<Time>) {
		let previous = self.ivars().wake.borrow_mut().take();

		if let Some(timer) = previous {
			timer.invalidate();
		}

		let Some(time) = time else {
			return;
		};
		let mut now = time;

		if let Some(host) = self.ivars().host.borrow_mut().as_mut() {
			now = host.engine.platform_mut().now();
		}

		let controller = Weak::from_retained(&self.retain());
		let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
			if let Some(controller) = controller.load() {
				controller.send(Event::Wake);
			}
		});
		let delay = (time - now).max(0.0) / 1000.0;
		// SAFETY: タイマーはメインスレッドの実行ループに登録され、block もそこだけで動く。
		let timer =
			unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(delay, false, &block) };

		*self.ivars().wake.borrow_mut() = Some(timer);
	}
}
