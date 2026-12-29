//! Engine の処理が終わった後に、依頼を AppKit へ反映する。
//!
//! 主な機能
//! - 次の描画と、指定時刻の呼び出しの予約
//! - IME とカーソルへの変更の通知
//! - 画像の読み込み結果の返答
//! - ウィンドウとメニューの設定の反映

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, Message};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};
use ruvo_platform::{Event, Lifecycle, Platform, Time, WindowOptions};

use super::cursor;
use super::host::Host;
use super::platform::Requests;
use super::surface;
use super::view::HostView;

/// 画面更新の通知を使えない macOS で、描く間隔（秒）。
const FRAME: f64 = 1.0 / 60.0;

impl HostView {
	/// Engine に処理をさせ、その間に出た依頼を反映する。Engine がなければ `None`。
	///
	/// 画像の結果を返すと新しい依頼が出ることがあるので、なくなるまで繰り返す。`drive` を
	/// クロージャの中から呼び直すと、型の実体化が終わらずコンパイルできない。
	pub fn drive<R>(&self, action: impl FnOnce(&mut Host) -> R) -> Option<R> {
		let (result, mut requests) = self.run(action)?;

		loop {
			let images = std::mem::take(&mut requests.images);
			let released = std::mem::take(&mut requests.released);

			self.apply(requests);

			if images.is_empty() && released.is_empty() {
				return Some(result);
			}

			let reply = self.run(|host| {
				host.finish_images(images);
				// 読み込みと解放が同時に届くことがあるので、解放を後にする。
				host.release_images(&released);
			});
			let Some(((), next)) = reply else {
				return Some(result);
			};

			requests = next;
		}
	}

	/// Engine を借りて処理をさせ、その間に出た依頼と一緒に返す。
	fn run<R>(&self, action: impl FnOnce(&mut Host) -> R) -> Option<(R, Requests)> {
		let mut host = self.ivars().host.borrow_mut();
		let host = host.as_mut()?;

		Some((action(host), host.take_requests()))
	}

	/// 依頼を AppKit に反映する。Engine を借りていないので、AppKit が読み返してもよい。
	fn apply(&self, requests: Requests) {
		if let Some(list) = requests.overlays {
			self.apply_overlays(list);
		}

		#[cfg(feature = "notifications")]
		if let Some(request) = requests.notification {
			ruvo_notifications_apple::start(
				self,
				request,
				|view| view.ivars().lifecycle.get() == Lifecycle::Active,
				|view, token, result| {
					view.drive(|host| host.engine.complete_notification(token, result));
				},
			);
		}

		#[cfg(feature = "location")]
		if let Some(token) = requests.location {
			self.start_location(token);
		}

		#[cfg(feature = "camera")]
		{
			// 前の撮影の取り消しと次の依頼が同時に届くことがあるので、取り消しを先にする。
			if let Some(token) = requests.capture_cancelled {
				self.cancel_camera(token);
			}

			if let Some(token) = requests.capture {
				self.open_camera(token);
			}
		}

		// 新しいメニューを先に置き、ウィンドウの変更で古い内容に戻らないようにする。
		for id in requests.closed_dialogs {
			self.close_dialog(id);
		}

		for request in requests.dialogs {
			self.queue_dialog(request);
		}

		if let Some(menus) = requests.menu {
			self.set_menu(&menus);
		}

		if let Some(options) = requests.window {
			self.schedule_window(options);
		}

		if let Some(time) = requests.wake {
			self.schedule_wake(time);
		}

		if let Some(input) = requests.text_input {
			// アプリが Ruvo の入力欄へ移したときだけ、編集中の OS の部品から入力先を戻す。
			if input.is_some() && self.ivars().typing_control.get().is_some() {
				self.take_typing();
			}

			self.set_input(input);
		}

		self.sync_marked_text();

		if let Some(cursor) = requests.cursor {
			self.ivars().cursor.set(cursor);
			cursor::native(cursor).set();
		}

		match requests.update {
			Some(Ok(())) => self.show_status(None),
			Some(Err(reason)) => self.show_error(&reason),
			None => {}
		}

		if requests.frame {
			self.request_frame();
		}

		// 画面を開くと、この関数を入れ子で呼ぶことがある。先の依頼を反映し終えてから始める。
		#[cfg(feature = "services")]
		ruvo_services_apple::apply_services!(self, requests.services);
	}

	/// アプリの Swift のコードなどに渡す。ビューは弱参照で借り、閉じたウィンドウを生かさない。
	#[cfg(feature = "native")]
	fn start_native(&self, token: u64, call: ruvo_platform::NativeCall) {
		#[cfg(feature = "mac")]
		if call.module == super::features::MODULE {
			return self.queue_feature(token, call);
		}

		let view = Weak::from_retained(&self.retain());
		let started = ruvo_native_apple::start(token, call, move |reply| {
			if let Some(view) = view.load() {
				view.service_result(token, reply);
			}
		});

		if let Err(error) = started {
			self.service_result(token, Err(error));
		}
	}

	/// Swift のコードが続けて届ける値を Engine に渡す。
	#[cfg(feature = "native")]
	pub(super) fn watch_native(&self) {
		let view = Weak::from_retained(&self.retain());

		ruvo_native_apple::listen(move |module, name, data| {
			if let Some(view) = view.load() {
				view.native_event(module, name, data);
			}
		});
	}

	/// 値を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "native")]
	pub(super) fn native_event(&self, module: &str, name: &str, data: &str) {
		self.drive(|host| host.engine.native_event(module, name, data));
	}

	/// 結果を独立した関数から渡し、drive の型を再帰的に展開しない。
	#[cfg(feature = "services")]
	pub(super) fn service_result(&self, token: u64, result: ruvo_services_apple::Reply) {
		self.drive(|host| host.engine.complete_service(token, result));
	}

	/// 位置を一度だけ求め、結果を Engine に返す。始められなければ、その理由を返す。
	#[cfg(feature = "location")]
	fn start_location(&self, token: u64) {
		let started = ruvo_location_apple::start(self, token, |view, token, result| {
			view.drive(|host| host.engine.complete_location(token, result));
		});

		if let Err(error) = started {
			self.drive(|host| host.engine.complete_location(token, Err(error)));
		}
	}

	/// 次の画面更新で描く。背面では描かず、前面に戻ったときに描く。
	pub fn request_frame(&self) {
		let ivars = self.ivars();

		if ivars.lifecycle.get() == Lifecycle::Background {
			return;
		}

		if let Some(link) = &*ivars.display_link.borrow() {
			link.setPaused(false);
			return;
		}

		if ivars.frame_timer.borrow().is_none() {
			*ivars.frame_timer.borrow_mut() = Some(self.timer(FRAME, Self::draw));
		}
	}

	/// 今の画面を描いて表示する。続きが必要なら、Engine の依頼で次の描画が決まる。
	pub fn draw(&self) {
		let ivars = self.ivars();

		if let Some(link) = &*ivars.display_link.borrow() {
			link.setPaused(true);
		}

		if let Some(timer) = ivars.frame_timer.take() {
			timer.invalidate();
		}

		let mut top = None;
		let image = self.drive(|host| {
			let image = host.draw()?;

			top = host.glass_top();
			Some(image)
		});

		if let Some(image) = image.flatten() {
			self.show_glass_top(top);

			if let Some(layer) = self.layer() {
				surface::present(&layer, &image);

				#[cfg(feature = "development")]
				if let Some(link) = ivars.link.borrow().as_ref() {
					link.presented();
				}
			}

			*ivars.image.borrow_mut() = Some(image);
			self.sync_accessibility();
		}
	}

	/// ウィンドウの設定を、いまの処理が終わった後で反映する。
	///
	/// 大きさを変えると、その場で描き直しが起きる。依頼の反映の途中で行うと、新しい画面の上に
	/// 古い依頼と画面を重ねてしまう。
	fn schedule_window(&self, options: WindowOptions) {
		let waiting = self.ivars().next_window.replace(Some(options));

		if waiting.is_none() {
			self.timer(0.0, |view| {
				if let Some(options) = view.ivars().next_window.take() {
					view.set_window(options);
				}
			});
		}
	}

	/// 指定した時刻に Engine を起こす。前の予約は取り消す。
	fn schedule_wake(&self, time: Option<Time>) {
		if let Some(timer) = self.ivars().wake.take() {
			timer.invalidate();
		}

		let Some(time) = time else {
			return;
		};
		let mut now = time;

		if let Some(host) = self.ivars().host.borrow_mut().as_mut() {
			now = host.engine.platform_mut().now();
		}

		let timer = self.timer((time - now).max(0.0) / 1000.0, |view| {
			view.drive(|host| host.engine.handle(Event::Wake));
		});

		*self.ivars().wake.borrow_mut() = Some(timer);
	}

	/// 1回だけ動くタイマーを始める。メニューの表示中やウィンドウの大きさの変更中も動く。
	pub fn timer(&self, delay: f64, action: impl Fn(&Self) + 'static) -> Retained<NSTimer> {
		let view = Weak::from_retained(&self.retain());
		let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
			if let Some(view) = view.load() {
				action(&view);
			}
		});

		// SAFETY: タイマーはメインスレッドの実行ループに登録され、block もそこだけで動く。
		// 実行ループのモードは、AppKit が用意する定数で変更されない。
		unsafe {
			let timer = NSTimer::timerWithTimeInterval_repeats_block(delay, false, &block);

			NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
			timer
		}
	}
}
