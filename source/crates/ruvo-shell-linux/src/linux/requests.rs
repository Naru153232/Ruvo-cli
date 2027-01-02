//! Engine の処理が終わった後に、依頼をウィンドウへ反映する。
//!
//! 主な機能
//! - 次の描画と、指定時刻の呼び出しの予約
//! - IME とカーソルへの変更の通知
//! - 画面の描画と表示

use std::time::{Duration, Instant};

use ruvo_desktop::{Drawn, Host, Requests};
use ruvo_platform::{Cursor, Event, Platform, Time};
use winit::window::CursorIcon;

use super::screen::Screen;
use super::status::Target;

impl Screen {
	/// Engine に処理をさせ、その間に出た依頼を反映する。Engine がなければ `None`。
	pub(super) fn drive<R>(&mut self, action: impl FnOnce(&mut Host) -> R) -> Option<R> {
		let (result, requests) = self.host.as_mut()?.run(action);

		self.apply(requests);
		Some(result)
	}

	/// 依頼をウィンドウに反映する。
	fn apply(&mut self, requests: Requests) {
		if let Some(time) = requests.wake {
			self.schedule_wake(time);
		}

		if let Some(input) = requests.text_input {
			self.set_input(input);
		}

		self.sync_composing();

		if let Some(cursor) = requests.cursor {
			self.set_cursor(cursor);
		}

		if let Some(update) = requests.update {
			match update {
				Ok(()) => self.status.clear(),
				Err(reason) => self.status.fail(&reason),
			}

			self.clock.request_frame();
		}

		#[cfg(feature = "video")]
		if let Some(overlays) = requests.overlays {
			self.players.set_overlays(&overlays);
		}

		if requests.frame {
			self.clock.request_frame();
		}
	}

	/// Engine の時計の時刻を、起こす予約に直す。
	fn schedule_wake(&mut self, time: Option<Time>) {
		let Some(host) = &mut self.host else {
			return;
		};
		let now = host.engine.platform_mut().now();
		// 変換できない値を渡されても、すぐ起こして Engine に決め直させる。
		let delay = time.map(|time| {
			Duration::try_from_secs_f64((time - now).max(0.0) / 1000.0).unwrap_or_default()
		});

		self.clock.wake_after(delay);
	}

	/// 時刻の来た処理をし、次に処理が必要な時刻を返す。
	pub fn tick(&mut self) -> Option<Instant> {
		if self.clock.take_wake() {
			self.drive(|host| host.engine.handle(Event::Wake));
		}

		#[cfg(feature = "media")]
		self.poll_media();

		if !self.hidden && self.clock.take_frame_due() {
			self.window.request_redraw();
		}

		let next = self.clock.next(!self.hidden);

		#[cfg(feature = "media")]
		let next = [next, self.players.next()].into_iter().flatten().min();

		next
	}

	/// 再生の変化を Engine に伝え、動画が進んでいれば描き直すよう頼む。
	#[cfg(feature = "media")]
	fn poll_media(&mut self) {
		let (events, _has_picture) = self.players.poll(!self.hidden);

		for (id, event) in events {
			self.drive(|host| host.engine.media_event(id, event));
		}

		#[cfg(feature = "video")]
		if _has_picture && !self.hidden && !self.advancing && self.players.has_pictures() {
			self.advancing = true;
			self.window.request_redraw();
		}
	}

	/// 今の画面を描いて表示する。続きが必要なら、Engine の依頼で次の描画が決まる。
	pub fn draw(&mut self) {
		#[cfg(feature = "video")]
		if std::mem::take(&mut self.advancing) && !self.clock.needs_frame() {
			self.show();
			return;
		}

		self.clock.start_frame();
		let mut pixels = std::mem::take(&mut self.pixels);
		let keeps = self.intact;
		let drawn = self.drive(|host| host.draw(&mut pixels, keeps));

		self.intact = matches!(drawn, Some(Drawn::Painted(..) | Drawn::Kept));
		let (width, height): (u32, u32) = match drawn {
			Some(Drawn::Painted(width, height)) => (width.into(), height.into()),
			// 画素は同じでも表示はする。Wayland は、表示に合わせて次に描く時期を知らせる。
			Some(Drawn::Kept) => self.painted,
			// Engine がなくても、説明は白い画面の上に出す。
			Some(Drawn::Failed) | None => {
				let bytes = self.size.width as usize * self.size.height as usize * 4;

				pixels.clear();
				pixels.resize(bytes, 255);
				(self.size.width, self.size.height)
			}
		};

		self.pixels = pixels;
		self.painted = (width, height);
		self.show_size(width, height);

		// スクロール中は読み上げ情報を作り直さない。
		// 依頼が反映されるように、`drive` の中で呼ぶ。
		if self.drive(|host| host.engine.defer_semantics()) != Some(true) {
			self.sync_accessibility();
		}
	}

	/// 最後に描いた画素に、進んだ動画を重ねて表示する。
	#[cfg(feature = "video")]
	fn show(&mut self) {
		let (width, height) = self.painted;

		self.show_size(width, height);
	}

	/// 描いた画素に、動画と接続の状況を重ねて表示する。
	fn show_size(&mut self, width: u32, height: u32) {
		if width == 0 || height == 0 {
			return;
		}

		let mut pixels = std::mem::take(&mut self.pixels);

		// 動画の下の画素は次の表示でも使うので、写しに重ねる。
		#[cfg(feature = "video")]
		if self.players.has_pictures() {
			let mut composed = std::mem::take(&mut self.composed);

			composed.clone_from(&pixels);
			self.players.compose(super::video_picture::Canvas {
				width: width as usize,
				height: height as usize,
				scale: self.scale as f32,
				pixels: &mut composed,
			});
			self.finish(width, height, &mut composed);
			self.composed = composed;
			self.pixels = pixels;
			return;
		}

		// 説明を重ねた画素は、説明が変わるか消えたときに使えない。
		self.intact &= self.status.message().is_none();
		self.finish(width, height, &mut pixels);
		self.pixels = pixels;
	}

	/// 接続の状況を重ねて表示する。
	fn finish(&mut self, width: u32, height: u32, pixels: &mut [u8]) {
		self.status.draw(Target {
			width: width as usize,
			height: height as usize,
			scale: self.scale as f32,
			pixels,
		});
		self.present(width, height, pixels);
	}

	/// 描いた画素を表示し、開発サーバーに知らせる。
	fn present(&mut self, width: u32, height: u32, pixels: &[u8]) {
		match self.canvas.present(width, height, pixels) {
			Ok(()) =>
			{
				#[cfg(feature = "development")]
				if let Some(connection) = &self.connection {
					connection.presented();
				}
			}
			Err(message) => eprintln!("[error] {message}"),
		}
	}

	/// カーソルの形を変える。
	fn set_cursor(&self, cursor: Cursor) {
		let icon = match cursor {
			Cursor::Default | Cursor::None => CursorIcon::Default,
			Cursor::Pointer => CursorIcon::Pointer,
			Cursor::Text => CursorIcon::Text,
			Cursor::Grab => CursorIcon::Grab,
			Cursor::Grabbing => CursorIcon::Grabbing,
			Cursor::NotAllowed => CursorIcon::NotAllowed,
			Cursor::Move => CursorIcon::Move,
			Cursor::Crosshair => CursorIcon::Crosshair,
			Cursor::Wait => CursorIcon::Wait,
			Cursor::ColResize => CursorIcon::ColResize,
			Cursor::RowResize => CursorIcon::RowResize,
		};

		self.window.set_cursor(icon);
		self.window.set_cursor_visible(cursor != Cursor::None);
	}
}
