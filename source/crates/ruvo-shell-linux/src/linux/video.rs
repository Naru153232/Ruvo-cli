//! GStreamer の playbin で音声と動画を再生する。
//!
//! 主な機能
//! - 番号ごとの再生の開始、操作、終了
//! - 状態と位置の変化の、Engine の通知への変換
//! - 動画の新しい画面の取り出し
//!
//! GStreamer は別のスレッドで動くが、変化は一定の間隔で読みに行くので、ここの処理はすべて画面の
//! スレッドで動く。重ね方は video_picture.rs に分けている。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ruvo_platform::{DeviceError, MediaCommand, MediaEvent, MediaKind, MediaSource, MediaSupport};

use super::video_gst;
use super::video_pipeline::{Pipeline, Signals};

/// 位置を知らせる間隔。
const TIME_INTERVAL: Duration = Duration::from_millis(250);
/// 映像を進めるために読む間隔。60 分の 1 秒より少し短くする。
const FRAME_INTERVAL: Duration = Duration::from_millis(15);
/// 映像を見せていないときに読む間隔。
const IDLE_INTERVAL: Duration = Duration::from_millis(50);

/// 一つのウィンドウが開いている再生のまとまり。
#[derive(Default)]
pub struct Players {
	pub(super) items: RefCell<BTreeMap<u64, Item>>,
	/// 次に読む時刻。読む必要がなければ `None`。
	next: RefCell<Option<Instant>>,
}

/// 一つの再生。
pub(super) struct Item {
	pipeline: Pipeline,
	kind: MediaKind,
	/// アプリに含まれるファイルか。読めない理由を分けるのに使う。
	is_file: bool,
	/// 長さと大きさが分かり、それを知らせたか。
	ready: bool,
	failed: bool,
	/// 再生を頼まれているか。
	wanted: bool,
	/// 再生中だと知らせてあるか。
	reported: bool,
	/// 通信のデータがたまるのを待っているか。
	buffering: bool,
	/// 位置を移している途中か。止まっていても、新しい画面が届く。
	seeking: bool,
	looping: bool,
	/// 最後まで再生して止まっているか。
	at_end: bool,
	rate: f64,
	/// 準備ができたら移る位置。
	target: Option<f64>,
	/// 最後に位置を知らせた時刻。
	told: Option<Instant>,
	/// 必要なデコーダーがなかったか。
	missing: bool,
	/// 一覧の中の順番と、映す要素。外れていれば `None`。
	#[cfg(feature = "video")]
	pub(super) overlay: Option<(usize, ruvo_platform::Overlay)>,
	pub(super) picture: super::video_pipeline::Picture,
}

impl ruvo_desktop::Players for Players {
	/// GStreamer と基本の部品がそろっているかを調べる。隠れても再生を続ける。
	fn support(&self) -> MediaSupport {
		let audio = video_gst::library().is_some_and(|gst| gst.has(c"playbin"));

		MediaSupport {
			audio,
			video: audio
				&& video_gst::library()
					.is_some_and(|gst| gst.has(c"appsink") && gst.has(c"videoconvert")),
			background: true,
		}
	}

	/// 開いて準備を始める。
	fn open(&self, id: u64, kind: MediaKind, source: MediaSource) -> Result<(), DeviceError> {
		let gst = video_gst::library().ok_or(DeviceError::Unavailable)?;
		let is_file = matches!(source, MediaSource::File { .. });
		let pipeline = Pipeline::open(gst, kind, source)?;

		self.items.borrow_mut().insert(
			id,
			Item {
				pipeline,
				kind,
				is_file,
				ready: false,
				failed: false,
				wanted: false,
				reported: false,
				buffering: false,
				seeking: false,
				looping: false,
				at_end: false,
				rate: 1.0,
				target: None,
				told: None,
				missing: false,
				#[cfg(feature = "video")]
				overlay: None,
				picture: Default::default(),
			},
		);
		self.wake();
		Ok(())
	}

	/// 開いた再生に指示する。変化は後から [`Players::poll`] で取り出す。
	fn control(&self, id: u64, command: MediaCommand) {
		if command == MediaCommand::Close {
			let item = self.items.borrow_mut().remove(&id);

			drop(item);
		} else if let Some(item) = self.items.borrow_mut().get_mut(&id) {
			item.control(command);
		}

		self.wake();
	}
}

impl Players {
	/// 次にイベントループへ戻ったときに読む。
	fn wake(&self) {
		self.next.replace(Some(Instant::now()));
	}

	/// 次に読む時刻を返す。
	pub fn next(&self) -> Option<Instant> {
		*self.next.borrow()
	}

	/// 時刻が来ていれば変化を集める。Engine に渡す変化と、新しい画面が届いたかを返す。
	///
	/// `visible` でない間は、読む間隔を長くする。
	pub fn poll(&self, visible: bool) -> (Vec<(u64, MediaEvent)>, bool) {
		let now = Instant::now();
		let mut events = Vec::new();
		let mut has_picture = false;

		if self.next().is_none_or(|next| next > now) {
			return (events, false);
		}

		let mut interval = None::<Duration>;

		for (id, item) in self.items.borrow_mut().iter_mut() {
			has_picture |= item.check(now, &mut |event| events.push((*id, event)));

			if let Some(wait) = item.interval(visible) {
				interval = Some(interval.map_or(wait, |interval| interval.min(wait)));
			}
		}

		self.next.replace(interval.map(|interval| now + interval));
		(events, has_picture)
	}
}

impl Item {
	/// 続けて読む必要があれば、その間隔を返す。
	fn interval(&self, visible: bool) -> Option<Duration> {
		if self.failed || (self.ready && !self.wanted && !self.reported && !self.seeking) {
			return None;
		}

		let is_moving = visible && self.ready && self.kind == MediaKind::Video;

		Some(if is_moving {
			FRAME_INTERVAL
		} else {
			IDLE_INTERVAL
		})
	}

	/// 指示を反映する。
	fn control(&mut self, command: MediaCommand) {
		match command {
			MediaCommand::Play => {
				if std::mem::take(&mut self.at_end) {
					self.seek(0.0);
				}

				self.wanted = true;
				self.apply_state();
			}
			MediaCommand::Pause => {
				self.wanted = false;
				self.apply_state();
			}
			MediaCommand::Seek(target) => self.seek(target),
			MediaCommand::Volume(volume) => self.pipeline.set_volume(volume),
			MediaCommand::Loop(enabled) => self.looping = enabled,
			MediaCommand::Muted(enabled) => self.pipeline.set_muted(enabled),
			MediaCommand::Rate(rate) => {
				let changed = self.rate != rate;

				self.rate = rate;

				// 速さは、位置を移すときにしか変えられない。終わった後は、次の再生で反映する。
				if changed && self.ready && !self.at_end {
					let position = self.pipeline.position().unwrap_or(0.0);

					self.seek(position);
				}
			}
			MediaCommand::Close => {}
		}
	}

	/// 準備とデータがそろい、頼まれている間だけ再生する。
	fn apply_state(&self) {
		if self.ready && !self.failed {
			self.pipeline.run(self.wanted && !self.buffering);
		}
	}

	/// 位置を移す。準備ができる前なら、待ってから移す。
	fn seek(&mut self, target: f64) {
		self.at_end = false;

		if !self.ready {
			self.target = Some(target);
			return;
		}

		self.seeking = self.pipeline.seek(target, self.rate);
	}

	/// 前に読んだときからの変化を渡す。新しい画面が届いたかを返す。
	fn check(&mut self, now: Instant, send: &mut impl FnMut(MediaEvent)) -> bool {
		if self.failed {
			return false;
		}

		let signals = self.pipeline.signals();

		self.missing |= signals.missing;

		if signals.failed || (!self.ready && self.pipeline.has_failed()) {
			self.fail(send);
			return false;
		}

		let settled = self.pipeline.is_settled();

		if !self.ready {
			if !settled {
				return false;
			}

			return self.become_ready(send);
		}

		// 移し終えたかを先に調べる。後に調べると、その間に届いた画面を残したまま読むのをやめる。
		self.seeking &= !settled;

		// 隠れていても取り出す。残すと、終わりの知らせが遅れ、戻ったときに前の画面が見える。
		let has_picture = self.pipeline.pull(&mut self.picture);

		self.follow_buffering(&signals);
		self.report(settled, now, send);

		if signals.ended {
			self.finish(send);
		}

		has_picture
	}

	/// 失敗を理由に分けて知らせ、止める。
	fn fail(&mut self, send: &mut impl FnMut(MediaEvent)) {
		self.failed = true;
		self.pipeline.run(false);
		send(MediaEvent::Failed(if self.missing {
			DeviceError::Unavailable
		} else if self.is_file {
			DeviceError::Corrupt
		} else {
			DeviceError::Io
		}));
	}

	/// 最初の画面、長さ、大きさを読んで知らせ、待たせていた指示を反映する。
	fn become_ready(&mut self, send: &mut impl FnMut(MediaEvent)) -> bool {
		let has_picture = self.pipeline.pull(&mut self.picture);

		// 映像のデコーダーだけがないと、音だけが流れてしまう。
		if self.kind == MediaKind::Video && !has_picture && self.missing {
			self.fail(send);
			return false;
		}

		self.ready = true;
		send(MediaEvent::Ready {
			duration: self.pipeline.duration(),
			width: self.picture.width,
			height: self.picture.height,
		});

		if self.target.is_some() || self.rate != 1.0 {
			let target = self.target.take().unwrap_or(0.0);

			self.seek(target);
		}

		self.apply_state();
		has_picture
	}

	/// 通信が追い付かない間は止めて、たまったら続ける。配信は止めると遅れるので、そのまま流す。
	fn follow_buffering(&mut self, signals: &Signals) {
		let Some(percent) = signals.buffering else {
			return;
		};
		let buffering = percent < 100 && !self.pipeline.is_live();

		if std::mem::replace(&mut self.buffering, buffering) != buffering {
			self.apply_state();
		}
	}

	/// 再生の開始、停止、位置を知らせる。
	fn report(&mut self, settled: bool, now: Instant, send: &mut impl FnMut(MediaEvent)) {
		if self.wanted && !self.reported && settled && !self.buffering {
			self.reported = true;
			send(MediaEvent::Playing);
		} else if !self.wanted && std::mem::take(&mut self.reported) {
			send(MediaEvent::Paused);
		}

		let is_due = self
			.told
			.is_none_or(|told| now.duration_since(told) >= TIME_INTERVAL);

		if self.reported
			&& is_due
			&& !self.seeking
			&& let Some(position) = self.pipeline.position()
		{
			self.told = Some(now);
			send(MediaEvent::Time(position));
		}
	}

	/// 最後まで再生した。繰り返すなら先頭から続け、そうでなければ止めて知らせる。
	fn finish(&mut self, send: &mut impl FnMut(MediaEvent)) {
		if !self.wanted {
			return;
		}

		if self.looping {
			self.seek(0.0);
			return;
		}

		self.wanted = false;
		self.reported = false;
		self.at_end = true;
		self.apply_state();
		send(MediaEvent::Ended);
	}
}
