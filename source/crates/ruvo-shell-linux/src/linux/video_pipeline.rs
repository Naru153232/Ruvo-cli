//! 一つの再生に使う GStreamer の部品のまとまり。

use std::cell::Cell;
use std::ffi::{CString, c_int, c_uint};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::marker::PhantomData;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::ptr::null_mut;

use ruvo_platform::{DeviceError, MediaKind, MediaSource};

use super::video_gst::*;

/// `GstPlayFlags` のうち使うもの。映像、音声、音量、インターレースの解除。
const PLAY_VIDEO: c_uint = 1;
const PLAY_AUDIO: c_uint = 1 << 1;
const PLAY_SOFT_VOLUME: c_uint = 1 << 4;
const PLAY_DEINTERLACE: c_uint = 1 << 9;

/// 映像を RGBA の並びに直し、最新の画面だけを残す受け口。
const VIDEO_SINK: &str = "videoconvert ! video/x-raw,format=RGBx ! appsink name=frames max-buffers=1 drop=true \
	 wait-on-eos=false";
/// 撮影したときの向きに合わせて回す部品。
const TURN: &str = "videoflip video-direction=auto ! ";

/// 1 秒のナノ秒数。
const SECOND: f64 = 1e9;

/// 取り出した画面。行の間に余白のない RGBA の並びで、4 番目の値は使わない。
#[derive(Default)]
pub struct Picture {
	pub width: u32,
	pub height: u32,
	pub pixels: Vec<u8>,
}

/// 前に読んだときから届いた知らせ。
#[derive(Default)]
pub struct Signals {
	pub ended: bool,
	pub failed: bool,
	/// 必要なデコーダーなどがない。
	pub missing: bool,
	/// たまったデータの割合。
	pub buffering: Option<c_int>,
}

/// 再生の間だけ残す、名前のないファイルに書く。
///
/// 作ってすぐに名前を消すので、アプリが強制的に終わっても残らない。
fn unnamed_file(bytes: &[u8]) -> io::Result<File> {
	thread_local! {
		/// このプロセスで最後に付けた番号。
		static LAST: Cell<u64> = const { Cell::new(0) };
	}

	let number = LAST.get() + 1;

	LAST.set(number);
	let name = format!("ruvo-media-{}-{number}", std::process::id());
	let path = std::env::temp_dir().join(name);

	// 前の起動が残したファイルは、同じ名前なら置き換えてよい。
	match fs::remove_file(&path) {
		Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
		_ => {}
	}

	let mut file = OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(0o600)
		.open(&path)?;

	fs::remove_file(&path)?;
	file.write_all(bytes)?;
	Ok(file)
}

/// playbin と、映像の受け口。
pub struct Pipeline {
	gst: &'static Gst,
	/// どれも参照を一つずつ所有し、手放すときに返す。`frames` は音声では null になる。
	player: Raw,
	bus: Raw,
	frames: Raw,
	/// 配信のように、先に準備して待てないものか。
	live: Cell<bool>,
	/// アプリに含まれるファイルの書き出し先。再生より後に閉じると、中身も消える。
	_file: Option<File>,
}

impl Pipeline {
	/// 作って準備を始める。読み込みは GStreamer のスレッドで進む。
	pub fn open(
		gst: &'static Gst,
		kind: MediaKind,
		source: MediaSource,
	) -> Result<Self, DeviceError> {
		let (address, file) = match source {
			MediaSource::Url(url) => (CString::new(url).map_err(|_| DeviceError::Invalid)?, None),
			// 形式は中身から見分けるので、拡張子は使わない。
			MediaSource::File { bytes, .. } => {
				let file = unnamed_file(&bytes).map_err(|_| DeviceError::Io)?;
				// 名前がなくても、開いている番号を通して開き直せる。
				let address = CString::new(format!("file:///proc/self/fd/{}", file.as_raw_fd()))
					.map_err(|_| DeviceError::Io)?;

				(address, Some(file))
			}
		};
		let player = gst.make(c"playbin").ok_or(DeviceError::Unavailable)?;
		// SAFETY: 作ったばかりの部品の参照を受け取り、bus の参照も一つ受け取る。
		let mut pipeline = unsafe {
			let player = (gst.gst_object_ref_sink)(player);

			Self {
				gst,
				player,
				bus: (gst.gst_element_get_bus)(player),
				frames: null_mut(),
				live: Cell::new(false),
				_file: file,
			}
		};
		let mut flags = PLAY_AUDIO | PLAY_SOFT_VOLUME;

		if kind == MediaKind::Video {
			flags |= PLAY_VIDEO | PLAY_DEINTERLACE;
			pipeline.add_video().ok_or(DeviceError::Unavailable)?;
		}

		// SAFETY: player は有効で、名前と型は playbin の公開された属性と同じである。
		unsafe {
			gst.set(player, c"uri", Value::Text(&address));
			gst.set(player, c"flags", Value::Flags(flags));

			// 速さを変えても声の高さを保つ。なければ、高さも変わるだけである。
			if let Some(filter) = gst.make(c"scaletempo") {
				gst.set(player, c"audio-filter", Value::Object(filter, PhantomData));
			}
		}

		// 失敗は signals か has_failed で分かる。
		pipeline.run(false);
		Ok(pipeline)
	}

	/// 映像の受け口を作って playbin に渡す。
	fn add_video(&mut self) -> Option<()> {
		let gst = self.gst;
		let turn = if gst.has(c"videoflip") { TURN } else { "" };
		let description = CString::new(format!("{turn}{VIDEO_SINK}")).ok()?;
		let mut error = null_mut();

		// SAFETY: 文字列は呼び出しの間有効である。作った部品は playbin の属性に渡すので playbin が
		// 所有し、名前で探した受け口の参照だけを自分で持つ。失敗の理由は一度だけ解放する。
		unsafe {
			let sink = (gst.gst_parse_bin_from_description)(description.as_ptr(), 1, &mut error);

			if !error.is_null() {
				(gst.g_error_free)(error);
			}

			if sink.is_null() {
				return None;
			}

			gst.set(self.player, c"video-sink", Value::Object(sink, PhantomData));
			self.frames = (gst.gst_bin_get_by_name)(sink, c"frames".as_ptr());
		}

		(!self.frames.is_null()).then_some(())
	}

	/// 再生するか、止めて待つ。
	pub fn run(&self, playing: bool) {
		let state = if playing { STATE_PLAYING } else { STATE_PAUSED };

		// SAFETY: 所有している部品の状態を変える。どのスレッドから呼んでもよい。
		let change = unsafe { (self.gst.gst_element_set_state)(self.player, state) };

		if change == CHANGE_NO_PREROLL {
			self.live.set(true);
		}
	}

	/// 配信のように、止めて待てないものか。
	pub fn is_live(&self) -> bool {
		self.live.get()
	}

	/// 状態の変化の結果を、待たずに読む。
	fn state(&self) -> c_int {
		// SAFETY: 所有している部品の状態を読む。書き込み先を渡さず、待つ時間は 0 にする。
		unsafe { (self.gst.gst_element_get_state)(self.player, null_mut(), null_mut(), 0) }
	}

	/// 頼んだ状態か位置に移り終えたか。
	pub fn is_settled(&self) -> bool {
		!matches!(self.state(), CHANGE_ASYNC | CHANGE_FAILURE)
	}

	/// 状態を変えられなかったか。
	pub fn has_failed(&self) -> bool {
		self.state() == CHANGE_FAILURE
	}

	/// 届いた知らせをすべて読む。
	pub fn signals(&self) -> Signals {
		let gst = self.gst;
		let mut signals = Signals::default();

		loop {
			// SAFETY: 取り出した知らせの参照を所有し、読み終えた後に一度だけ手放す。
			unsafe {
				let message = (gst.gst_bus_pop)(self.bus);

				if message.is_null() {
					return signals;
				}

				match gst.message_kind(message) {
					MESSAGE_EOS => signals.ended = true,
					MESSAGE_ERROR => {
						signals.failed = true;
						signals.missing |= gst.is_missing_plugin(message);
					}
					MESSAGE_WARNING => signals.missing |= gst.is_missing_plugin(message),
					MESSAGE_BUFFERING => {
						let mut percent = 100;

						(gst.gst_message_parse_buffering)(message, &mut percent);
						signals.buffering = Some(percent);
					}
					// 音の出力先が変わった。一度止めると、新しい時計を選び直す。
					MESSAGE_CLOCK_LOST => {
						self.run(false);
						self.run(true);
					}
					_ => {}
				}

				(gst.gst_mini_object_unref)(message);
			}
		}
	}

	/// 位置と速さを変える。受け付けられたかを返す。
	pub fn seek(&self, target: f64, rate: f64) -> bool {
		// SAFETY: 所有している部品に数値だけを渡す。
		let accepted = unsafe {
			(self.gst.gst_element_seek)(
				self.player,
				rate,
				FORMAT_TIME,
				SEEK_FLUSH_ACCURATE,
				SEEK_SET,
				(target * SECOND) as i64,
				SEEK_NONE,
				-1,
			)
		};

		accepted != 0
	}

	/// 今の位置の秒数。まだ分からなければ `None`。
	pub fn position(&self) -> Option<f64> {
		self.query(self.gst.gst_element_query_position)
	}

	/// 全体の秒数。配信のように終わりのないものでは `None`。
	pub fn duration(&self) -> Option<f64> {
		self.query(self.gst.gst_element_query_duration)
	}

	/// 時間を問い合わせて秒数に直す。
	fn query(&self, ask: unsafe extern "C" fn(Raw, c_int, *mut i64) -> c_int) -> Option<f64> {
		let mut value = -1;
		// SAFETY: 所有している部品に問い合わせ、書き込み先は呼び出しの間有効である。
		let known = unsafe { ask(self.player, FORMAT_TIME, &mut value) } != 0;

		(known && value >= 0).then_some(value as f64 / SECOND)
	}

	/// 0 から 1 の音量にする。
	pub fn set_volume(&self, volume: f64) {
		// SAFETY: 所有している playbin の、数値の属性である。
		unsafe { self.gst.set(self.player, c"volume", Value::Number(volume)) };
	}

	/// 音を消すか戻す。
	pub fn set_muted(&self, muted: bool) {
		// SAFETY: 所有している playbin の、真偽の属性である。
		unsafe { self.gst.set(self.player, c"mute", Value::Flag(muted)) };
	}

	/// 新しい画面があれば `picture` に写す。あったかを返す。
	pub fn pull(&self, picture: &mut Picture) -> bool {
		if self.frames.is_null() {
			return false;
		}

		let gst = self.gst;

		// SAFETY: 所有している受け口から、待たずに取り出す。参照は写した後に一度だけ手放す。
		unsafe {
			// 止まっているときと、位置を移した直後の画面は、別に届く。再生中の画面を先に求めると、
			// こちらは捨てられる。
			let mut sample = (gst.gst_app_sink_try_pull_preroll)(self.frames, 0);

			if sample.is_null() {
				sample = (gst.gst_app_sink_try_pull_sample)(self.frames, 0);
			}

			if sample.is_null() {
				return false;
			}

			let copied = self.copy(sample, picture);

			(gst.gst_mini_object_unref)(sample);
			copied.is_some()
		}
	}

	/// 画面の大きさを読み、画素を写す。大きさと合わないものは捨てる。
	///
	/// # Safety
	///
	/// `sample` は、まだ手放していない `GstSample` であること。
	unsafe fn copy(&self, sample: Raw, picture: &mut Picture) -> Option<()> {
		let gst = self.gst;

		// SAFETY: sample が有効な間だけ、その中身を読む。写す長さは、確かめた書き込み先の長さである。
		unsafe {
			let caps = (gst.gst_sample_get_caps)(sample);
			let buffer = (gst.gst_sample_get_buffer)(sample);

			if caps.is_null() || buffer.is_null() {
				return None;
			}

			let structure = (gst.gst_caps_get_structure)(caps, 0);
			let (mut width, mut height) = (0, 0);

			if (gst.gst_structure_get_int)(structure, c"width".as_ptr(), &mut width) == 0
				|| (gst.gst_structure_get_int)(structure, c"height".as_ptr(), &mut height) == 0
			{
				return None;
			}

			let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
			let length = (width as usize)
				.checked_mul(height as usize)?
				.checked_mul(4)?;

			if length == 0 || (gst.gst_buffer_get_size)(buffer) != length {
				return None;
			}

			picture.pixels.resize(length, 0);

			let copied =
				(gst.gst_buffer_extract)(buffer, 0, picture.pixels.as_mut_ptr().cast(), length);

			if copied != length {
				return None;
			}

			picture.width = width;
			picture.height = height;
		}

		Some(())
	}
}

impl Drop for Pipeline {
	/// 止めてから参照を手放す。ファイルは、この後にフィールドが捨てられるときに閉じる。
	fn drop(&mut self) {
		// SAFETY: 所有している参照を一度だけ手放す。止め終えるまで待つので、以後は GStreamer の
		// スレッドもこの再生を使わない。
		unsafe {
			(self.gst.gst_element_set_state)(self.player, STATE_NULL);

			if !self.frames.is_null() {
				(self.gst.gst_object_unref)(self.frames);
			}

			(self.gst.gst_object_unref)(self.bus);
			(self.gst.gst_object_unref)(self.player);
		}
	}
}
