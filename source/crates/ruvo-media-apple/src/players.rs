//! 番号ごとの AVPlayer を持ち、変化をホストに知らせる。
//!
//! AVPlayer の状態はキー値監視でも受け取れるが、任意の時点で再入するため、再生中と準備中だけ
//! 一定の間隔で読む。最後まで再生したことだけは、繰り返しに隙間を作らないよう通知で受け取る。

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
#[cfg(feature = "video")]
use objc2_av_foundation::AVPlayerLayer;
use objc2_av_foundation::{
	AVPlayer, AVPlayerItem, AVPlayerItemDidPlayToEndTimeNotification, AVPlayerItemStatus,
	AVPlayerTimeControlStatus,
};
use objc2_core_media::CMTime;
use objc2_foundation::{
	NSNotification, NSNotificationCenter, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer, NSURL,
};
#[cfg(feature = "video")]
use objc2_quartz_core::CALayer;
use ruvo_host_apple::callback;
use ruvo_platform::{DeviceError, MediaCommand, MediaEvent, MediaSource};

use crate::file::TemporaryFile;

/// 変化の届け先。メインスレッドで、[`Players`] の処理の外から呼ぶ。
pub type Sink = Box<dyn Fn(u64, MediaEvent)>;

/// 状態と位置を読む間隔（秒）。
const INTERVAL: f64 = 0.25;

/// 位置を CMTime にするときの 1 秒あたりの刻み。動画のよくあるフレーム数で割り切れる。
const TIMESCALE: i32 = 600;

/// 終わりに達したとみなす、残りの秒数。
const END_MARGIN: f64 = 0.05;

thread_local! {
	/// 通知のブロックは別のスレッドで作られ、捨てられうるので、番号だけを持たせてここから引く。
	static OWNERS: RefCell<BTreeMap<u64, Weak<Inner>>> = const { RefCell::new(BTreeMap::new()) };
	static LAST_OWNER: Cell<u64> = const { Cell::new(0) };
}

/// 一つの画面が開いている再生のまとまり。手放すとすべて止まる。
pub struct Players {
	inner: Rc<Inner>,
}

/// タイマーと通知からも使う本体。
struct Inner {
	owner: u64,
	items: RefCell<BTreeMap<u64, Item>>,
	timer: RefCell<Option<Retained<NSTimer>>>,
	send: Sink,
}

/// 一つの再生。
struct Item {
	player: Retained<AVPlayer>,
	item: Retained<AVPlayerItem>,
	observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
	/// アプリに含まれる音声の書き出し先。再生より後に消す。
	file: Option<TemporaryFile>,
	/// 再生できる状態になり、それを知らせたか。
	ready: bool,
	/// 読めなくなったことを知らせたか。
	failed: bool,
	/// 再生を頼まれているか。
	wanted: bool,
	/// 再生中だと知らせてあるか。
	reported: bool,
	looping: bool,
	/// 再生の速さ。
	rate: f32,
	/// 最後まで再生して止まっているか。
	at_end: bool,
	/// 準備ができたら移る位置。
	target: Option<f64>,
	/// 最後に知らせた位置。
	position: f64,
	/// 動画を映すレイヤー。初めて重ねるときに作る。
	#[cfg(feature = "video")]
	layer: Option<Retained<AVPlayerLayer>>,
}

/// 秒数を CMTime にする。
fn time(seconds: f64) -> CMTime {
	// SAFETY: 数値だけを受け取り、値を返す関数である。
	unsafe { CMTime::with_seconds(seconds, TIMESCALE) }
}

/// CMTime を秒数にする。決まっていない値は `None`。
fn seconds(time: CMTime) -> Option<f64> {
	// SAFETY: 値を渡して数値を受け取るだけの関数である。
	let value = unsafe { time.seconds() };

	(value.is_finite() && value >= 0.0).then_some(value)
}

/// 消音スイッチが入っていても、利用者が始めた再生の音を出す。
#[cfg(target_os = "ios")]
fn prepare_session() {
	use objc2_avf_audio::{AVAudioSession, AVAudioSessionCategoryPlayback};

	// SAFETY: 共有のセッションにメインスレッドで設定する。種類の名前は OS の定数で変わらない。
	// 設定できなくても、標準の種類のまま再生できる。
	unsafe {
		if let Some(category) = AVAudioSessionCategoryPlayback {
			let _ = AVAudioSession::sharedInstance().setCategory_error(category);
		}
	}
}

/// macOS にはアプリごとの音声セッションがない。
#[cfg(not(target_os = "ios"))]
fn prepare_session() {}

impl Players {
	/// 変化の届け先を決めて、空で始める。
	pub fn new(send: Sink) -> Self {
		let owner = LAST_OWNER.get() + 1;
		let inner = Rc::new(Inner {
			owner,
			items: RefCell::default(),
			timer: RefCell::default(),
			send,
		});

		LAST_OWNER.set(owner);
		OWNERS.with_borrow_mut(|owners| owners.insert(owner, Rc::downgrade(&inner)));
		Self { inner }
	}

	/// 開いて準備を始める。
	pub fn open(&self, id: u64, source: MediaSource) -> Result<(), DeviceError> {
		let mtm = MainThreadMarker::new().ok_or(DeviceError::Unavailable)?;
		let (url, file) = match source {
			MediaSource::Url(url) => {
				let url = NSURL::URLWithString(&NSString::from_str(&url));

				(url.ok_or(DeviceError::Invalid)?, None)
			}
			MediaSource::File { extension, bytes } => {
				let file =
					TemporaryFile::create(&extension, &bytes).map_err(|_| DeviceError::Io)?;
				let path = NSString::from_str(file.path().ok_or(DeviceError::Io)?);

				(NSURL::fileURLWithPath(&path), Some(file))
			}
		};
		// SAFETY: メインスレッドで、有効な URL から作る。
		let (item, player) = unsafe {
			let item = AVPlayerItem::playerItemWithURL(&url, mtm);
			let player = AVPlayer::playerWithPlayerItem(Some(&item), mtm);

			(item, player)
		};
		let observer = observe_end(self.inner.owner, id, &item);

		self.inner.items.borrow_mut().insert(
			id,
			Item {
				player,
				item,
				observer,
				file,
				ready: false,
				failed: false,
				wanted: false,
				reported: false,
				looping: false,
				rate: 1.0,
				at_end: false,
				target: None,
				position: 0.0,
				#[cfg(feature = "video")]
				layer: None,
			},
		);
		self.inner.update_timer();
		Ok(())
	}

	/// 動画を映すレイヤーを返す。同じ番号には同じレイヤーを返し、合わせ方だけを変える。
	/// 開いていない番号なら `None`。
	#[cfg(feature = "video")]
	pub fn video_layer(&self, id: u64, fit: ruvo_platform::VideoFit) -> Option<Retained<CALayer>> {
		use objc2_av_foundation::{
			AVLayerVideoGravityResize, AVLayerVideoGravityResizeAspect,
			AVLayerVideoGravityResizeAspectFill,
		};

		let mut items = self.inner.items.borrow_mut();
		let item = items.get_mut(&id)?;
		// SAFETY: メインスレッドで、この再生の AVPlayer からレイヤーを作る。
		let layer = item.layer.get_or_insert_with(|| unsafe {
			AVPlayerLayer::playerLayerWithPlayer(Some(&item.player))
		});
		// SAFETY: OS が用意する定数で、変更されない。
		let gravity = unsafe {
			match fit {
				ruvo_platform::VideoFit::Contain => AVLayerVideoGravityResizeAspect,
				ruvo_platform::VideoFit::Cover => AVLayerVideoGravityResizeAspectFill,
				ruvo_platform::VideoFit::Fill => AVLayerVideoGravityResize,
			}
		};

		if let Some(gravity) = gravity {
			// SAFETY: メインスレッドで、OS の定数を渡す。
			unsafe { layer.setVideoGravity(gravity) };
		}

		Some(Retained::into_super(layer.clone()))
	}

	/// 開いた再生に指示する。変化は後から届け先に渡し、この中では呼ばない。
	pub fn control(&self, id: u64, command: MediaCommand) {
		if command == MediaCommand::Close {
			let item = self.inner.items.borrow_mut().remove(&id);

			// 一覧を借りたまま OS の後始末をしないよう、取り出してから捨てる。
			drop(item);
		} else if let Some(item) = self.inner.items.borrow_mut().get_mut(&id) {
			item.control(command);
		}

		self.inner.update_timer();
	}
}

impl Inner {
	/// 知らせる変化がありうる間だけ、一定の間隔で状態を読む。
	fn update_timer(self: &Rc<Self>) {
		let is_active = self.items.borrow().values().any(Item::is_active);
		let mut timer = self.timer.borrow_mut();

		if !is_active {
			if let Some(timer) = timer.take() {
				timer.invalidate();
			}

			return;
		}

		if timer.is_some() {
			return;
		}

		let inner = Rc::downgrade(self);
		let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
			callback(|| {
				if let Some(inner) = inner.upgrade() {
					inner.poll();
				}
			});
		});

		// SAFETY: タイマーはメインスレッドの実行ループに登録し、block もそこだけで動いて捨てられる。
		// 実行ループのモードは OS が用意する定数で変更されない。
		*timer = Some(unsafe {
			let timer = NSTimer::timerWithTimeInterval_repeats_block(INTERVAL, true, &block);

			NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
			timer
		});
	}

	/// 変化を集めてから知らせる。届け先が新しい指示を出せるよう、借用を終えてから呼ぶ。
	fn poll(self: &Rc<Self>) {
		let mut events = Vec::new();

		let ids: Vec<u64> = self.items.borrow().keys().copied().collect();

		for id in ids {
			// 借用を境界の内側に置き、失敗の後始末を始める前に解く。
			let checked = callback(|| {
				if let Some(item) = self.items.borrow_mut().get_mut(&id) {
					item.check(&mut |event| events.push((id, event)));
				}

				true
			});

			// 読むたびに失敗し続けないよう、この再生だけを失敗にして知らせる。
			if !checked && let Some(item) = self.items.borrow_mut().get_mut(&id) {
				item.failed = true;
				events.push((id, MediaEvent::Failed(DeviceError::Io)));
			}
		}

		self.update_timer();

		// 一件の届け先が失敗しても、残りは知らせる。
		for (id, event) in events {
			callback(|| (self.send)(id, event));
		}
	}

	/// 最後まで再生した。繰り返すなら先頭から続け、そうでなければ知らせる。
	fn ended(self: &Rc<Self>, id: u64) {
		let has_ended = self
			.items
			.borrow_mut()
			.get_mut(&id)
			.is_some_and(Item::finish);

		self.update_timer();

		if has_ended {
			(self.send)(id, MediaEvent::Ended);
		}
	}
}

impl Drop for Inner {
	/// 届け先の画面がなくなるので、タイマーも止める。
	fn drop(&mut self) {
		if let Some(timer) = self.timer.take() {
			timer.invalidate();
		}

		// アプリの終了時は、先にこの変数が片付いていることがある。
		let _ = OWNERS.try_with(|owners| owners.borrow_mut().remove(&self.owner));
	}
}

impl Item {
	/// 状態を読み続ける必要があるか。
	fn is_active(&self) -> bool {
		!self.failed && (!self.ready || self.wanted || self.reported)
	}

	/// 再生以外の指示も含めて、AVPlayer に反映する。
	fn control(&mut self, command: MediaCommand) {
		// SAFETY: このファイルの処理はすべてメインスレッドで動き、AVPlayer を作ったのも同じである。
		unsafe {
			match command {
				MediaCommand::Play => {
					prepare_session();

					if std::mem::take(&mut self.at_end) {
						self.seek(0.0);
					}

					self.wanted = true;
					self.start();
				}
				MediaCommand::Pause => {
					self.wanted = false;
					self.player.pause();
				}
				MediaCommand::Seek(target) => self.seek(target),
				MediaCommand::Volume(volume) => self.player.setVolume(volume as f32),
				MediaCommand::Loop(enabled) => self.looping = enabled,
				MediaCommand::Muted(enabled) => self.player.setMuted(enabled),
				MediaCommand::Rate(rate) => {
					self.rate = rate as f32;

					// 止まっている間に速さを入れると再生が始まる。
					if self.wanted {
						self.player.setRate(self.rate);
					}
				}
				MediaCommand::Close => {}
			}
		}
	}

	/// 指定の速さで再生を始める。
	fn start(&self) {
		// SAFETY: メインスレッドで呼ぶ。
		unsafe {
			self.player.play();

			if self.rate != 1.0 {
				self.player.setRate(self.rate);
			}
		}
	}

	/// 位置を移す。準備ができる前に頼むと無視されることがあるので、待ってから移す。
	fn seek(&mut self, target: f64) {
		self.at_end = false;
		self.position = target;

		if !self.ready {
			self.target = Some(target);
			return;
		}

		// SAFETY: メインスレッドで、有限の時刻を渡す。
		unsafe {
			self.player.seekToTime_toleranceBefore_toleranceAfter(
				time(target),
				time(0.0),
				time(0.0),
			);
		}
	}

	/// 前に読んだときからの変化を渡す。
	fn check(&mut self, send: &mut impl FnMut(MediaEvent)) {
		if self.failed {
			return;
		}

		// SAFETY: メインスレッドで値を読むだけで、参照を残さない。
		let (status, control, now) = unsafe {
			(
				self.item.status(),
				self.player.timeControlStatus(),
				seconds(self.player.currentTime()),
			)
		};

		if status == AVPlayerItemStatus::Failed {
			self.failed = true;
			// 同梱したファイルを読めないのは、中身が対応する形式ではない場合だけである。
			send(MediaEvent::Failed(if self.file.is_some() {
				DeviceError::Corrupt
			} else {
				DeviceError::Io
			}));
			return;
		}

		if status != AVPlayerItemStatus::ReadyToPlay {
			return;
		}

		// SAFETY: メインスレッドで値を読むだけである。
		let duration = seconds(unsafe { self.item.duration() });

		if !self.ready {
			let (width, height) = self.size();

			self.ready = true;
			send(MediaEvent::Ready {
				duration,
				width,
				height,
			});

			if let Some(target) = self.target.take() {
				self.seek(target);
				return;
			}
		}

		let now = now.unwrap_or(self.position);

		if control == AVPlayerTimeControlStatus::Playing && !self.reported {
			self.reported = true;
			send(MediaEvent::Playing);
		} else if control == AVPlayerTimeControlStatus::Paused && self.reported {
			let is_ending =
				self.wanted && duration.is_some_and(|duration| now >= duration - END_MARGIN);

			// 終わりに達して止まったときは、続けて届く終了の通知に任せる。
			if !is_ending {
				self.reported = false;
				self.wanted = false;
				send(MediaEvent::Paused);
			}
		}

		if self.wanted && now != self.position {
			self.position = now;
			send(MediaEvent::Time(now));
		}
	}

	/// 動画の縦横の画素数。音声と、分からないときは 0。
	#[cfg(feature = "video")]
	fn size(&self) -> (u32, u32) {
		// SAFETY: メインスレッドで値を読むだけである。
		let size = unsafe { self.item.presentationSize() };
		let pixels = |value: f64| (value.is_finite() && value > 0.0).then(|| value.round() as u32);

		pixels(size.width)
			.zip(pixels(size.height))
			.unwrap_or((0, 0))
	}

	/// 音声だけを組み込んだアプリでは、大きさを読まない。
	#[cfg(not(feature = "video"))]
	fn size(&self) -> (u32, u32) {
		(0, 0)
	}

	/// 終了の通知を受けて、繰り返すか止まる。止まって知らせる必要があれば `true`。
	fn finish(&mut self) -> bool {
		if !self.wanted {
			return false;
		}

		if self.looping {
			self.seek(0.0);
			self.start();
			return false;
		}

		self.wanted = false;
		self.reported = false;
		self.at_end = true;
		true
	}
}

impl Drop for Item {
	/// 通知を外して再生を止める。ファイルは、この後にフィールドが捨てられるときに消える。
	fn drop(&mut self) {
		// SAFETY: 登録したときに返された値をそのまま渡し、メインスレッドで止める。
		unsafe {
			NSNotificationCenter::defaultCenter().removeObserver(self.observer.as_ref());
			self.player.pause();
			self.player.replaceCurrentItemWithPlayerItem(None);
		}
	}
}

/// 最後まで再生した通知を、メインスレッドで受け取る。
fn observe_end(
	owner: u64,
	id: u64,
	item: &AVPlayerItem,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
	let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
		callback(|| {
			DispatchQueue::main().exec_async(move || {
				callback(|| {
					let inner =
						OWNERS.with_borrow(|owners| owners.get(&owner).and_then(Weak::upgrade));

					if let Some(inner) = inner {
						inner.ended(id);
					}
				});
			});
		});
	});

	// SAFETY: block は番号だけを持つので、どのスレッドで呼ばれ、捨てられてもよい。対象は
	// AVPlayerItem で、通知の名前は OS の定数である。
	unsafe {
		NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
			Some(AVPlayerItemDidPlayToEndTimeNotification),
			Some(item.as_ref()),
			None,
			&block,
		)
	}
}
