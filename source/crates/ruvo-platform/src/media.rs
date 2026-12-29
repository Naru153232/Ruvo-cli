//! 音声と動画の再生を、ホストに頼むための型。
//!
//! 画面や OS に依存しない指示と通知だけを決める。数字で受け渡すホストは、ここにある番号を使う。

use crate::DeviceError;

/// 同時に開ける再生の数。閉じ忘れたアプリが OS の再生機能を使い切るのを防ぐ。
pub const MEDIA_LIMIT: usize = 32;

/// ホストが再生できるもの。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MediaSupport {
	pub audio: bool,
	pub video: bool,
	/// アプリが背面にある間も再生を続けられるか。偽なら Engine が止め、戻ったときに再開する。
	pub background: bool,
}

/// 再生するものの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
	Audio,
	Video,
}

/// 再生するデータの場所。渡す前に Engine が検査する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaSource {
	/// https か http の URL。
	Url(String),
	/// アプリに含まれるファイル。`extension` は小文字の拡張子で、形式の手掛かりにする。
	File { extension: String, bytes: Vec<u8> },
}

/// 開いた再生への指示。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
	/// 再生する。最後まで再生した後なら、先頭から始める。準備中なら、できしだい始める。
	Play,
	Pause,
	/// 先頭からの秒数へ移る。準備中なら、できしだい移る。
	Seek(f64),
	/// 0 から 1 の音量。
	Volume(f64),
	Loop(bool),
	Muted(bool),
	/// 再生の速さ。0.5 から 2 で、1 が通常。
	Rate(f64),
	/// 止めて、使っている資源を手放す。以後は通知しない。
	Close,
}

/// 再生の変化。ホストは UI スレッドで、Engine の処理が終わってから渡す。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaEvent {
	/// 再生できるようになった。配信のように終わりのないものは、長さを持たない。
	/// 大きさは動画だけにあり、音声では 0 になる。
	Ready {
		duration: Option<f64>,
		width: u32,
		height: u32,
	},
	Playing,
	/// 止まった。アプリの指示のほか、着信や別のアプリの再生でも起こる。
	Paused,
	/// 今の位置。再生中に毎秒 4 回ほど知らせる。
	Time(f64),
	/// 最後まで再生した。繰り返しを指定しているときは知らせない。
	Ended,
	/// 利用者の操作がないなどの理由で、OS かブラウザが再生を始めさせなかった。
	Blocked,
	Failed(DeviceError),
}

impl MediaCommand {
	/// 数字だけを渡すホストのための、指示の番号と値。
	pub fn encode(self) -> (u32, f64) {
		match self {
			Self::Play => (0, 0.0),
			Self::Pause => (1, 0.0),
			Self::Seek(time) => (2, time),
			Self::Volume(volume) => (3, volume),
			Self::Loop(enabled) => (4, f64::from(u8::from(enabled))),
			Self::Muted(enabled) => (5, f64::from(u8::from(enabled))),
			Self::Close => (6, 0.0),
			Self::Rate(rate) => (7, rate),
		}
	}
}

impl MediaEvent {
	/// 数字だけを渡すホストの通知を読む。知らない番号は `None`。
	///
	/// `value` は、準備できたときの長さ（不明なら負か有限でない値）、位置、失敗の種類
	/// （1 は形式の誤り、ほかは読み込みの失敗）を表す。
	pub fn decode(kind: u32, value: f64, width: u32, height: u32) -> Option<Self> {
		Some(match kind {
			0 => Self::Ready {
				duration: (value.is_finite() && value >= 0.0).then_some(value),
				width,
				height,
			},
			1 => Self::Playing,
			2 => Self::Paused,
			3 => Self::Time(value),
			4 => Self::Ended,
			5 => Self::Blocked,
			6 if value == 1.0 => Self::Failed(DeviceError::Corrupt),
			6 => Self::Failed(DeviceError::Io),
			_ => return None,
		})
	}
}
