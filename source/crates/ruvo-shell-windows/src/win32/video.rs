//! Media Foundation の IMFMediaEngine で音声と動画を再生する。
//!
//! 主な機能
//! - 番号ごとの再生の開始、操作、終了
//! - 届いた通知の、Engine の通知への変換
//! - 動画を映す子ウィンドウの、要素の位置への配置
//!
//! 動画は、見える範囲の子ウィンドウと、その中の動画の大きさのウィンドウの二重にして、描画面の上に
//! 重ねる。どちらも無効にしてあるので、マウスの操作は親のウィンドウに届く。

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use ruvo_platform::{DeviceError, MediaCommand, MediaEvent, MediaKind, MediaSource, MediaSupport};
use windows::Win32::Foundation::HWND;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{BSTR, Interface};

use super::video_notify::{Library, Notice, Notices, listener};
use super::window::Window;

/// 一つのウィンドウが開いている再生のまとまり。メインスレッドだけで使う。
pub struct Players {
	window: HWND,
	/// 最初に調べたときに読み込む。使えない環境では `None` のままにする。
	library: OnceCell<Option<Library>>,
	items: RefCell<BTreeMap<u64, Item>>,
	notices: Notices,
}

/// 一つの再生。
struct Item {
	engine: IMFMediaEngineEx,
	/// アプリに含まれるファイルか。読めない理由を分けるのに使う。
	is_file: bool,
	/// 長さと大きさが分かり、それを知らせたか。
	ready: bool,
	/// 準備ができたら移る位置。
	target: Option<f64>,
	#[cfg(feature = "video")]
	surface: Option<surface::Surface>,
}

impl Players {
	/// 空で始める。動画は `window` の中に表示する。
	pub fn new(window: HWND) -> Self {
		Self {
			window,
			library: OnceCell::new(),
			items: RefCell::default(),
			notices: Notices::default(),
		}
	}

	/// 読み込んだ Media Foundation を返す。
	fn library(&self) -> Option<&Library> {
		self.library.get_or_init(Library::load).as_ref()
	}

	/// 再生を作り、読み込みを始める。
	fn create(&self, id: u64, kind: MediaKind, source: MediaSource) -> Result<Item, DeviceError> {
		let library = self.library().ok_or(DeviceError::Unavailable)?;
		let listener = listener(id, self.window, self.notices.clone());
		#[cfg(feature = "video")]
		let surface = (kind == MediaKind::Video)
			.then(|| surface::Surface::new(self.window))
			.transpose()
			.map_err(|_| DeviceError::Unavailable)?;
		let flags = match kind {
			MediaKind::Audio => MF_MEDIA_ENGINE_AUDIOONLY.0 as u32,
			MediaKind::Video => 0,
		};
		// SAFETY: 渡す値はどれも呼び出しの間有効で、必要な参照は作られた側が増やす。映す先の
		// ウィンドウは、再生を終わらせるまで surface が持つ。
		let engine = unsafe {
			let create = || {
				let attributes = library.attributes()?;

				attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &listener)?;

				#[cfg(feature = "video")]
				if let Some(surface) = &surface {
					attributes.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, surface.target())?;
				}

				library
					.factory
					.CreateInstance(flags, &attributes)?
					.cast::<IMFMediaEngineEx>()
			};

			create().map_err(|_: windows::core::Error| DeviceError::Unavailable)?
		};
		let is_file = matches!(source, MediaSource::File { .. });
		// 作った後に失敗しても、手放すときに終わらせる。
		let item = Item {
			engine,
			is_file,
			ready: false,
			target: None,
			#[cfg(feature = "video")]
			surface,
		};

		item.load(library, source).map_err(|_| DeviceError::Io)?;
		Ok(item)
	}

	/// たまった通知を、Engine に渡す変化に直す。
	fn take_events(&self) -> Vec<(u64, MediaEvent)> {
		let mut items = self.items.borrow_mut();

		self.notices
			.take()
			.into_iter()
			.filter_map(|notice| {
				// 閉じた後に届いたものは捨てる。
				let event = items.get_mut(&notice.id)?.event(&notice)?;

				Some((notice.id, event))
			})
			.collect()
	}

	/// すべて止めて手放す。ウィンドウが破棄される前に呼ぶ。
	pub fn close_all(&self) {
		// 一覧を借りたまま OS の後始末をしないよう、取り出してから捨てる。
		let items = self.items.take();

		drop(items);
	}
}

impl ruvo_desktop::Players for Players {
	/// Media Foundation があれば、どちらも再生できる。最小化しても続ける。
	fn support(&self) -> MediaSupport {
		let available = self.library().is_some();

		MediaSupport {
			audio: available,
			video: available,
			background: true,
		}
	}

	/// 開いて準備を始める。
	fn open(&self, id: u64, kind: MediaKind, source: MediaSource) -> Result<(), DeviceError> {
		let item = self.create(id, kind, source)?;

		self.items.borrow_mut().insert(id, item);
		Ok(())
	}

	/// 開いた再生に指示する。変化は後から通知で届く。
	fn control(&self, id: u64, command: MediaCommand) {
		if command == MediaCommand::Close {
			let item = self.items.borrow_mut().remove(&id);

			drop(item);
		} else if let Some(item) = self.items.borrow_mut().get_mut(&id) {
			item.control(command);
		}
	}
}

impl Item {
	/// 再生する場所を渡す。読み込みは別のスレッドで進み、結果は通知で届く。
	fn load(&self, library: &Library, source: MediaSource) -> windows::core::Result<()> {
		// SAFETY: 文字列と stream は呼び出しの間有効で、必要なものは受け取った側が写すか参照を増やす。
		// 中身は SHCreateMemStream が写すので、bytes は残さなくてよい。
		unsafe {
			self.engine.EnableTimeUpdateTimer(true)?;

			match source {
				MediaSource::Url(url) => self.engine.SetSource(&BSTR::from(url)),
				MediaSource::File { extension, bytes } => {
					let stream = SHCreateMemStream(Some(&bytes))
						.ok_or_else(windows::core::Error::from_thread)?;
					// 名前は、拡張子で形式を見分けるためだけに使われる。
					let name = BSTR::from(format!("media.{extension}"));

					self.engine
						.SetSourceFromByteStream(&library.byte_stream(&stream)?, &name)
				}
			}
		}
	}

	/// 指示を反映する。失敗は通知で届くか、次の指示で直るので、ここでは伝えない。
	fn control(&mut self, command: MediaCommand) {
		// SAFETY: 作ったスレッドで、有効な再生に数値だけを渡す。
		let _ = unsafe {
			match command {
				MediaCommand::Play => {
					if self.engine.IsEnded().as_bool() {
						let _ = self.engine.SetCurrentTime(0.0);
					}

					// 準備中なら、できしだい始まる。
					self.engine.Play()
				}
				MediaCommand::Pause => self.engine.Pause(),
				MediaCommand::Seek(target) if self.ready => self.engine.SetCurrentTime(target),
				MediaCommand::Seek(target) => {
					self.target = Some(target);
					Ok(())
				}
				MediaCommand::Volume(volume) => self.engine.SetVolume(volume),
				MediaCommand::Loop(enabled) => self.engine.SetLoop(enabled),
				MediaCommand::Muted(enabled) => self.engine.SetMuted(enabled),
				MediaCommand::Rate(rate) => {
					// 読み込みで戻らないように、既定の速さも変える。
					let _ = self.engine.SetDefaultPlaybackRate(rate);

					self.engine.SetPlaybackRate(rate)
				}
				MediaCommand::Close => Ok(()),
			}
		};
	}

	/// 通知を Engine に渡す変化に直す。伝えなくてよいものは `None`。
	fn event(&mut self, notice: &Notice) -> Option<MediaEvent> {
		// SAFETY: 作ったスレッドで、状態を読むだけである。
		let (is_paused, is_ended) = unsafe {
			(
				self.engine.IsPaused().as_bool(),
				self.engine.IsEnded().as_bool(),
			)
		};

		match MF_MEDIA_ENGINE_EVENT(notice.event as i32) {
			MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA if !self.ready => Some(self.become_ready()),
			MF_MEDIA_ENGINE_EVENT_PLAYING => Some(MediaEvent::Playing),
			// 最後まで再生したときも届くことがあるので、終了の通知だけにする。
			MF_MEDIA_ENGINE_EVENT_PAUSE if !is_ended => Some(MediaEvent::Paused),
			MF_MEDIA_ENGINE_EVENT_TIMEUPDATE if !is_paused && !is_ended => {
				// SAFETY: 作ったスレッドで、値を読むだけである。
				let time = unsafe { self.engine.GetCurrentTime() };

				Some(MediaEvent::Time(time))
			}
			MF_MEDIA_ENGINE_EVENT_ENDED => Some(MediaEvent::Ended),
			MF_MEDIA_ENGINE_EVENT_ERROR => {
				let is_network = notice.detail == MF_MEDIA_ENGINE_ERR_NETWORK.0 as usize;

				// 同梱したファイルを読めないのは、中身が対応する形式ではない場合だけである。
				Some(MediaEvent::Failed(if self.is_file && !is_network {
					DeviceError::Corrupt
				} else {
					DeviceError::Io
				}))
			}
			_ => None,
		}
	}

	/// 長さと大きさを読み、待たせていた位置へ移る。
	fn become_ready(&mut self) -> MediaEvent {
		let (mut width, mut height) = (0, 0);

		self.ready = true;

		// SAFETY: 作ったスレッドで呼び、書き込み先は呼び出しの間有効である。音声では大きさを
		// 読めずに失敗し、0 のままになる。
		let duration = unsafe {
			let _ = self
				.engine
				.GetNativeVideoSize(Some(&mut width), Some(&mut height));

			if let Some(target) = self.target.take() {
				let _ = self.engine.SetCurrentTime(target);
			}

			self.engine.GetDuration()
		};

		#[cfg(feature = "video")]
		if let Some(surface) = &mut self.surface {
			surface.size = (width, height);
		}

		MediaEvent::Ready {
			duration: (duration.is_finite() && duration >= 0.0).then_some(duration),
			width,
			height,
		}
	}
}

impl Drop for Item {
	/// 再生を終わらせる。映していたウィンドウは、この後で破棄される。
	fn drop(&mut self) {
		// SAFETY: 作ったスレッドで一度だけ呼ぶ。以後はこの再生を使わない。
		let _ = unsafe { self.engine.Shutdown() };
	}
}

impl Window {
	/// このウィンドウの再生のまとまりを返す。最初に呼ばれたときに作る。
	pub fn players(&self) -> Rc<Players> {
		self.media
			.get_or_init(|| Rc::new(Players::new(self.handle.get())))
			.clone()
	}

	/// たまった通知を Engine に渡す。
	pub fn receive_media(&self) {
		for (id, event) in self.players().take_events() {
			self.drive(|host| host.engine.media_event(id, event));
		}
	}
}

/// 動画を映すウィンドウ。
#[cfg(feature = "video")]
#[path = "video_surface.rs"]
mod surface;
