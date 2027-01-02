//! Engine の処理が終わった後に、依頼を Win32 へ反映する。
//!
//! 主な機能
//! - 次の描画と、指定時刻の呼び出しの予約
//! - カーソル、入力欄、診断の表示への反映
//! - Engine と通信の終了

use ruvo_desktop::{Drawn, Host, Requests};
use ruvo_platform::{Event, Lifecycle, Platform, Time};
use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::cursor;
use super::window::Window;

/// タイマーの番号。
const WAKE: usize = 1;
const FRAME: usize = 2;

/// OS がメッセージの処理を受け持つ間に描く間隔。
const FRAME_INTERVAL: u32 = 16;

/// Win32 のタイマーに指定できる最長の時間。
const LONGEST: f64 = i32::MAX as f64;

impl Window {
	/// Engine に処理をさせ、その間に出た依頼を反映する。Engine がなければ `None`。
	///
	/// クリップボードの読み書きなどの途中で OS が別のメッセージを届けると、Engine を使用中に
	/// 呼ばれることがある。そのときは二重に借用せず、何もしない。
	pub fn drive<R>(&self, action: impl FnOnce(&mut Host) -> R) -> Option<R> {
		let (result, requests) = {
			let mut host = self.host.try_borrow_mut().ok()?;

			host.as_mut()?.run(action)
		};

		self.apply(requests);
		Some(result)
	}

	/// 依頼を Win32 に反映する。Engine を借りていないので、OS がすぐに呼び返してもよい。
	fn apply(&self, requests: Requests) {
		if let Some(time) = requests.wake {
			self.schedule_wake(time);
		}

		if let Some(input) = requests.text_input {
			self.set_input(input);

			if input.is_some() {
				self.leave_control();
			}
		}

		if let Some(cursor) = requests.cursor
			&& self.cursor.replace(cursor) != cursor
			&& self.tracking.get()
		{
			cursor::show(cursor);
		}

		match requests.update {
			Some(Ok(())) => self.show_status(None),
			Some(Err(reason)) => self.show_error(&reason),
			None => {}
		}

		if requests.frame {
			self.request_frame();
		}

		self.queue_native(requests.native);

		if let Some(overlays) = requests.overlays {
			self.apply_controls(&overlays);
			#[cfg(feature = "native")]
			self.apply_overlays(&overlays);
			#[cfg(feature = "video")]
			self.players().set_overlays(&overlays);
		}

		#[cfg(feature = "video")]
		self.players().place(self.scale());

		self.queue_dialogs(requests.dialogs);
		self.sync_composing();
	}

	/// 次の画面更新で描く。背面では描かず、前面に戻ったときに描く。
	fn request_frame(&self) {
		if self.lifecycle.get() == Lifecycle::Background {
			return;
		}

		self.frame.set(true);
		self.start_frame_timer();
	}

	/// 描く予定があり、OS がメッセージの処理を受け持っていれば、タイマーを始める。
	pub fn start_frame_timer(&self) {
		if self.frame.get() && self.modal.get() {
			// SAFETY: 自分のウィンドウに WM_TIMER を届けてもらう。関数は渡さない。
			unsafe { SetTimer(Some(self.handle.get()), FRAME, FRAME_INTERVAL, None) };
		}
	}

	/// 描画用のタイマーを止める。
	pub fn stop_frame_timer(&self) {
		// SAFETY: 自分のウィンドウのタイマーだけを止める。動いていなければ失敗するだけである。
		let _ = unsafe { KillTimer(Some(self.handle.get()), FRAME) };
	}

	/// 今の画面を描いて表示する。続きが必要なら、Engine の依頼で次の描画が決まる。
	pub fn draw(&self) {
		self.frame.set(false);

		// 描いている間に WM_PAINT が届いてもよいように、画素を取り出しておく。
		let mut pixels = self.pixels.take();
		let keeps = self.painted.get() != (0, 0);
		let drawn = self.drive(|host| host.draw(&mut pixels, keeps));

		self.pixels.replace(pixels);

		match drawn {
			Some(Drawn::Painted(width, height)) => self.painted.set((width, height)),
			Some(Drawn::Kept) => {}
			Some(Drawn::Failed) | None => self.painted.set((0, 0)),
		}

		// スクロール中は読み上げ情報を作り直さない。
		// 依頼が反映されるように、`drive` の中で呼ぶ。
		let defer = self.drive(|host| host.engine.defer_semantics()) == Some(true);

		if self.painted.get() == (0, 0) {
			return;
		}

		// 画素が同じなら出し直さない。OS が求める描き直しは、WM_PAINT が前の画素で答える。
		if self.missed.replace(false) || drawn != Some(Drawn::Kept) {
			// SAFETY: 自分のウィンドウ全体を描き直すよう頼み、その場で WM_PAINT を処理させる。
			unsafe {
				let _ = InvalidateRect(Some(self.handle.get()), None, false);
				let _ = UpdateWindow(self.handle.get());
			}
		}

		self.refresh_controls();

		#[cfg(feature = "development")]
		if let Some(connection) = &*self.connection.borrow() {
			connection.presented();
		}

		if !defer {
			self.sync_accessibility();
		}
	}

	/// 指定した時刻に Engine を起こす。前の予約は取り消す。
	fn schedule_wake(&self, time: Option<Time>) {
		// SAFETY: 自分のウィンドウのタイマーだけを止める。動いていなければ失敗するだけである。
		let _ = unsafe { KillTimer(Some(self.handle.get()), WAKE) };
		let Some(time) = time else {
			return;
		};
		let mut now = time;

		if let Ok(mut host) = self.host.try_borrow_mut()
			&& let Some(host) = host.as_mut()
		{
			now = host.engine.platform_mut().now();
		}

		let delay = (time - now).ceil().clamp(0.0, LONGEST) as u32;

		// SAFETY: 自分のウィンドウに WM_TIMER を届けてもらう。関数は渡さない。
		unsafe { SetTimer(Some(self.handle.get()), WAKE, delay, None) };
	}

	/// 時間が来たタイマーを止め、対応する処理をする。
	pub fn timer(&self, id: usize) {
		// SAFETY: 自分のウィンドウのタイマーだけを止める。どちらも1回だけ使う。
		let _ = unsafe { KillTimer(Some(self.handle.get()), id) };

		match id {
			WAKE => {
				self.drive(|host| host.engine.handle(Event::Wake));
			}
			FRAME if self.frame.get() => self.draw(),
			_ => {}
		}
	}

	/// 描画と通信を止め、Engine を破棄する。
	pub fn shut_down(&self) {
		self.frame.set(false);
		self.pressure.take();

		#[cfg(feature = "development")]
		self.connection.take();

		#[cfg(feature = "media")]
		self.players().close_all();

		// 使用中なら、ここでは破棄せず、プロセスの終了時に手放す。
		if let Ok(mut host) = self.host.try_borrow_mut() {
			*host = None;
		}
	}
}
