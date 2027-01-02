//! Engine の処理が終わった後に、依頼を UIKit へ反映する。
//!
//! 主な機能
//! - 届いた順の処理と、描いた画素の表示
//! - 次の描画と、指定時刻の呼び出しの予約
//! - キーボードの表示と、IME への変更の通知

use std::ptr::NonNull;

use block2::RcBlock;
#[cfg(feature = "haptics")]
use objc2::MainThreadOnly;
use objc2::rc::Weak;
use objc2::{DefinedClass, Message};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::NSTimer;
#[cfg(feature = "haptics")]
use objc2_ui_kit::{
	UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator,
	UINotificationFeedbackType, UISelectionFeedbackGenerator,
};
use ruvo_platform::{Event, Lifecycle, NodeId, Platform, SemanticsNode, Time};

use super::controller::RootController;
use super::host::{Frame, GlassUpdates, Host};
use super::moving::Moving;
use super::platform::Requests;
use super::surface;
use super::timing;

/// Engine を借りている間に受け取った、UIKit に反映する値。
struct Work {
	requests: Requests,
	/// 端からのスワイプで戻る先。
	back: Option<NodeId>,
}

/// 重ねた部品の後に反映する、ガラスより手前の面と読み上げ情報。
type After = (
	Option<Option<CFRetained<CGImage>>>,
	GlassUpdates,
	Option<Vec<SemanticsNode>>,
);

impl RootController {
	/// Engine に処理をさせ、その間に出た依頼を反映する。
	///
	/// ほかの処理の途中で呼ばれたら、終わった後に届いた順で行い、`None` を返す。Engine がない
	/// ときも `None` になる。結果に応じた後処理は [`Self::in_order`] の中で行う。
	pub fn drive<R>(&self, action: impl FnOnce(&mut Host) -> R + 'static) -> Option<R> {
		self.in_order(move |screen| screen.drive_now(action))
			.flatten()
	}

	/// 後処理まで含めた一続きの処理を、届いた順に行う。中では [`Self::drive_now`] を使う。
	pub(super) fn in_order<R>(&self, action: impl FnOnce(&Self) -> R + 'static) -> Option<R> {
		self.ivars().events.dispatch(self, action)
	}

	/// 順番を取った処理の中で、Engine を動かして依頼を反映する。`in_order` の中だけで呼ぶ。
	pub(super) fn drive_now<R>(&self, action: impl FnOnce(&mut Host) -> R) -> Option<R> {
		let (result, work) = self.collect(action)?;

		self.apply(work, None);
		Some(result)
	}

	/// Engine を借りて処理をさせ、反映する依頼を受け取る。戻るときには借用を終えている。
	fn collect<R>(&self, action: impl FnOnce(&mut Host) -> R) -> Option<(R, Work)> {
		let active = self.ivars().lifecycle.get() == Lifecycle::Active;

		self.ivars().events.with_host(self, |host| {
			let result = action(host);

			host.deliver_images();
			let back = if active {
				host.engine.swipe_target()
			} else {
				None
			};
			let requests = host.take_requests(active);

			(result, Work { requests, back })
		})
	}

	/// 1画面分を描いてレイヤーに渡す。入力の処理と重ならないよう `Events::draw` から呼ぶ。
	///
	/// 画素、重ねた部品、手前の面の順に、同じ画面の更新で差し替える。
	pub(super) fn draw(&self) {
		let state = self.ivars();

		state.frame_requested.set(false);
		// 操作が頼んだ描画だけを記録する。
		let _scope = timing::frame();

		timing::mark("draw begin");
		// 描いた画素と重ねた OS の部品の位置を、同じ画面の更新で反映する。
		let _together = surface::together();
		let redraw = state.redraw.get();
		let Some((frame, work)) = self.collect(|host| {
			// 前の処理が途中で失敗していれば、残した画素を信用せずに描き直す。
			if redraw {
				host.forget_drawn();
			}

			timing::mark("host.draw begin");
			let frame = host.draw();

			timing::mark("host.draw end");
			frame
		}) else {
			return self.pause_idle_clock();
		};
		let after = self.apply(work, frame);

		if let Some((top, children, nodes)) = after {
			self.show_glass_children(children);

			if let Some(top) = top {
				self.show_glass_top(top);
			}

			timing::mark("glass end");
			self.start_transition();

			// スクロール中は読み上げ情報を作り直さない。
			if let Some(nodes) = nodes {
				let started = super::trace::enabled().then(super::trace::now);

				self.text_view().sync_accessibility(nodes);
				timing::mark("accessibility end");

				if let Some(started) = started {
					super::trace::log(format_args!(
						"accessibility {:.2}ms",
						super::trace::millis(started)
					));
				}
			}

			if super::trace::enabled() {
				super::trace::log(format_args!("layers-set"));
			}
		}

		state.redraw.set(false);
		self.pause_idle_clock();
	}

	/// 描いた画素をレイヤーに渡す。重ねた部品の後に反映する値は、そのまま返す。
	fn present(&self, frame: Frame) -> After {
		// 新しい画素を出す前に、いま見えている画面の写しを取る。
		if let Some(kind) = &frame.transition {
			self.prepare_transition(kind);
		}

		let layer = self.text_view().layer();

		{
			// 下の面と手前のレイヤーは、同じ画面の更新で差し替える。
			let _batch = surface::batch();

			if let Some(image) = &frame.image {
				surface::present(&layer, image);
				#[cfg(not(feature = "development"))]
				self.finish_launch();
			}

			if let Some(front) = &frame.moving {
				self.ivars()
					.moving
					.borrow_mut()
					.get_or_insert_with(|| Moving::new(&layer))
					.show(front);
			} else {
				self.ivars().moving.take();
			}
		}

		#[cfg(feature = "development")]
		if let Some(link) = self.ivars().link.borrow().as_ref() {
			link.presented();
		}

		(frame.top, frame.children, frame.nodes)
	}

	/// 続きの描画の依頼がなければ、画面更新の時計を止める。
	fn pause_idle_clock(&self) {
		if !self.ivars().frame_requested.get()
			&& let Some(link) = &*self.ivars().display_link.borrow()
		{
			link.setPaused(true);
		}
	}

	/// 処理が途中で失敗した後、次の画面更新で全部の面を描き直す。
	///
	/// 描き直しも失敗したら時計を止め、次の入力が描画を求めるまで待つ。失敗する処理を
	/// 画面の更新のたびに繰り返さないためである。
	pub(super) fn recover(&self) {
		if self.ivars().redraw.replace(true) && !self.ivars().frame_requested.get() {
			self.pause_idle_clock();
		} else {
			self.request_frame();
		}
	}

	/// 依頼を UIKit に反映する。ここからは UIKit が Engine を読み返してもよい。
	fn apply(&self, work: Work, frame: Option<Frame>) -> Option<After> {
		let Work { mut requests, back } = work;
		let sheets = requests.overlays.as_mut().map(super::sheet::take_all);
		// 背面のガラスや入力欄を差し替える前に、新しい面が必要とする写しだけを取る。
		let snapshot = sheets
			.as_deref()
			.and_then(|panels| self.sheet_snapshot(panels));
		let after = frame.map(|frame| {
			let after = self.present(frame);

			timing::mark("present end");
			after
		});

		self.sync_back(back);
		let changed = requests.overlays.is_some();
		let leaving = requests.overlays.map(|list| {
			let leaving = self.apply_overlays(list);

			timing::mark("overlays end");
			leaving
		});
		if let Some(sheets) = sheets {
			let depth = self.ivars().sheets.borrow().len();

			timing::mark("sync_sheet begin");
			self.sync_sheet(sheets, snapshot);
			timing::mark("sync_sheet end");
			// 入力先の変更が届く場合は、閉じた子のキーボードを出し直さない。
			if self.ivars().sheets.borrow().len() < depth
				&& requests.text_input.is_none()
				&& !self.ivars().typing.get()
			{
				self.restore_input();
			}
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
			self.show_status(result.as_ref().err().map(String::as_str));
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

		// OS の画面を開く処理は、UIKit が入力先や画面の大きさを変えるので、ほかの依頼の後に行う。
		// 途中で届いた返答と入力は待ち行列に入り、ここにある依頼をすべて反映した後に続く。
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
		requests
			.capture
			.apply(|id| self.cancel_camera(id), |id| self.open_camera(id));

		self.apply_screen();

		for id in requests.closed_dialogs {
			self.close_dialog(id);
		}

		for request in &requests.dialogs {
			self.open_dialog(request);
		}

		#[cfg(feature = "services")]
		ruvo_services_apple::apply_services!(self, requests);
		after
	}

	/// OS 固有の機能を Swift のライブラリに渡す。画面は弱参照で借り、閉じた画面を生かさない。
	#[cfg(feature = "native")]
	fn start_native(
		&self,
		native: std::rc::Rc<ruvo_native_apple::NativeCalls>,
		token: u64,
		call: ruvo_platform::NativeCall,
	) {
		let screen = Weak::from_retained(&self.retain());
		let started = native.start(token, call, move |reply| {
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
		self.drive(move |host| host.engine.complete_service(token, result));
	}

	/// 非同期の返答を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "notifications")]
	fn notification_result(
		&self,
		token: u64,
		result: Result<ruvo_platform::NotificationOutcome, ruvo_platform::DeviceError>,
	) {
		self.drive(move |host| host.engine.complete_notification(token, result));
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
		self.drive(move |host| host.engine.complete_location(token, result));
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
		self.drive(move |host| {
			host.engine.handle(event);
		});
	}

	/// 次の画面更新で描く。背面では描かず、前面に戻ったときに描く。
	pub fn request_frame(&self) {
		if self.ivars().lifecycle.get() == Lifecycle::Background {
			return;
		}

		self.ivars().frame_requested.set(true);
		timing::request_frame();

		if let Some(link) = &*self.ivars().display_link.borrow()
			&& link.isPaused()
		{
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
		let now = self
			.ivars()
			.events
			.with_host(self, |host| host.engine.platform_mut().now())
			.unwrap_or(time);
		let controller = Weak::from_retained(&self.retain());
		let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
			ruvo_host_apple::callback(|| {
				if let Some(controller) = controller.load() {
					controller.send(Event::Wake);
				}
			});
		});
		let delay = (time - now).max(0.0) / 1000.0;
		// SAFETY: タイマーはメインスレッドの実行ループに登録され、block もそこだけで動く。
		let timer =
			unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(delay, false, &block) };

		*self.ivars().wake.borrow_mut() = Some(timer);
	}
}
