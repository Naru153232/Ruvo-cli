//! 音声と動画の再生を、ブラウザの要素に頼む。
//!
//! 使わないアプリの wasm に入らないよう、宣言も通知の受け口もこのファイルに分ける。関数の並びは
//! `web/media.js` と一致させること。

use ruvo_platform::{MediaCommand, MediaEvent, MediaKind, MediaSource};

use super::exports::with_app;

#[link(wasm_import_module = "ruvo")]
unsafe extern "C" {
	/// URL から読み込みを始める。`video` は動画なら 1。
	fn media_open(id: f64, video: u32, url: *const u8, len: usize);
	/// 渡したファイルを複製して開く。
	fn media_open_data(
		id: f64,
		video: u32,
		extension: *const u8,
		extension_len: usize,
		data: *const u8,
		len: usize,
	);
	/// 開いた再生に指示する。
	fn media_control(id: f64, command: u32, value: f64);
	/// 重ねる動画を置き換える。1 件は `Overlay::encode` の 13 個の数。
	#[cfg(any(feature = "video", not(feature = "packaged")))]
	fn media_overlays(values: *const f64, count: usize);
}

/// 読み込みを始める。番号は JS の整数の範囲にあることを Engine が確かめている。
pub fn open(id: u64, kind: MediaKind, source: &MediaSource) {
	let video = u32::from(kind == MediaKind::Video);

	match source {
		MediaSource::Url(url) => {
			// SAFETY: 文字列は呼び出しの間だけ有効な借用で、JS は戻る前に写し取る。
			unsafe { media_open(id as f64, video, url.as_ptr(), url.len()) }
		}
		MediaSource::File { extension, bytes } => {
			// SAFETY: 二つの範囲は呼び出しの間だけ有効な借用で、JS は戻る前に写し取る。
			unsafe {
				media_open_data(
					id as f64,
					video,
					extension.as_ptr(),
					extension.len(),
					bytes.as_ptr(),
					bytes.len(),
				);
			}
		}
	}
}

/// 開いた再生に指示する。
pub fn control(id: u64, command: MediaCommand) {
	let (command, value) = command.encode();

	// SAFETY: 数値だけを渡す。
	unsafe { media_control(id as f64, command, value) }
}

/// 重ねる動画を置き換える。位置は CSS のピクセルで渡す。
#[cfg(any(feature = "video", not(feature = "packaged")))]
pub fn set_overlays(overlays: &[ruvo_platform::Overlay]) {
	let values: Vec<f64> = overlays
		.iter()
		.filter_map(|overlay| overlay.encode(1.0))
		.flatten()
		.collect();

	// SAFETY: 配列は呼び出しの間だけ有効な借用で、JS は戻る前に写し取る。
	unsafe { media_overlays(values.as_ptr(), values.len()) }
}

/// 再生の変化が届いた。
#[unsafe(no_mangle)]
extern "C" fn ruvo_media_event(id: f64, kind: u32, value: f64, width: u32, height: u32) {
	if let Some(event) = MediaEvent::decode(kind, value, width, height) {
		with_app(false, |app| app.media_event(id as u64, event));
	}
}
