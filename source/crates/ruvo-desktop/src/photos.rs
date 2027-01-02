//! Windows と Linux の `ruvo/photos`。写真ライブラリの代わりに、ファイルの選択と「ピクチャ」フォルダを使う。
//!
//! 主な機能
//! - 選んだ画像を長辺 `maxDimension` 以下の JPEG にして返す
//! - base64 の画像か動画を「ピクチャ」フォルダに保存する
//!
//! 許可の確認はないので、`status` は常に `authorized`。画像の内容やパスは記録しない。

use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, prelude::BASE64_STANDARD};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};
use ruvo_platform::{DeviceError, NativeCall, ServiceReply};
use serde_json::{Value, json};

use crate::native::{Outcome, deliver};

/// 機能の名前。
pub(crate) const MODULE: &str = "photos";
/// 一度に返す画像の base64 の合計の上限。iOS の実装と同じ値。
const TOTAL_BYTES: usize = 2_800_000 * 4 / 3;
/// 読み込む画像ファイル一つの上限。
const SOURCE_BYTES: u64 = 64 * 1024 * 1024;

/// 画面のスレッドを止めないように、別のスレッドで処理する。
pub(crate) fn start(token: u64, call: NativeCall) {
	let spawned = std::thread::Builder::new()
		.name("ruvo-photos".to_owned())
		.spawn(move || {
			let result = handle(&call).map(|value| ServiceReply::Json(value.to_string()));

			deliver(Outcome::Reply(token, result));
		});

	if spawned.is_err() {
		deliver(Outcome::Reply(token, Err(DeviceError::Io)));
	}
}

/// 手続きを一つ実行する。
fn handle(call: &NativeCall) -> Result<Value, DeviceError> {
	let args: Value = serde_json::from_str(&call.args).map_err(|_| DeviceError::Invalid)?;

	match call.method.as_str() {
		"status" | "requestAccess" => Ok(json!("authorized")),
		"save" => save(&args),
		"pick" => pick(&args),
		_ => Err(DeviceError::Invalid),
	}
}

/// ファイルの選択画面で画像を選んでもらう。何も選ばずに閉じたら中止とする。
fn pick(args: &Value) -> Result<Value, DeviceError> {
	let limit = args["maxDimension"]
		.as_f64()
		.unwrap_or(2048.0)
		.clamp(64.0, 4096.0) as u32;
	let quality = args["quality"].as_f64().unwrap_or(0.85).clamp(0.1, 1.0);
	let count = args["limit"].as_i64().unwrap_or(1).clamp(0, 10);
	let dialog =
		rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]);
	let paths = if count == 1 {
		dialog.pick_file().map(|path| vec![path])
	} else {
		dialog.pick_files()
	};
	let mut paths = paths.ok_or(DeviceError::Cancelled)?;

	if count > 0 {
		paths.truncate(count as usize);
	}

	let mut photos = Vec::new();
	let mut total = 0;

	for path in paths {
		let photo = convert(&path, limit, (quality * 100.0).round() as u8)?;

		total += photo["data"].as_str().map_or(0, str::len);

		if total > TOTAL_BYTES {
			return Err(DeviceError::TooLarge);
		}

		photos.push(photo);
	}

	Ok(Value::Array(photos))
}

/// 画像を読み、写真の向きを直して、長辺 `limit` 以下の JPEG にする。
fn convert(path: &std::path::Path, limit: u32, quality: u8) -> Result<Value, DeviceError> {
	let size = std::fs::metadata(path).map_err(|_| DeviceError::Io)?.len();

	if size > SOURCE_BYTES {
		return Err(DeviceError::TooLarge);
	}

	let reader = ImageReader::open(path)
		.and_then(ImageReader::with_guessed_format)
		.map_err(|_| DeviceError::Io)?;
	let mut decoder = reader.into_decoder().map_err(|_| DeviceError::Corrupt)?;
	let (width, height) = decoder.dimensions();

	// 展開でメモリを使い切る大きさは断る。
	if crate::fit(width, height).is_none() {
		return Err(DeviceError::TooLarge);
	}

	let orientation = decoder.orientation().map_err(|_| DeviceError::Corrupt)?;
	let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| DeviceError::Corrupt)?;

	picture.apply_orientation(orientation);

	let (original_width, original_height) = (picture.width(), picture.height());

	if original_width.max(original_height) > limit {
		picture = picture.resize(limit, limit, FilterType::Triangle);
	}

	// JPEG は透明を持てないので、白の上に重ねる。
	let mut pixels = picture.into_rgba8();

	for pixel in pixels.pixels_mut() {
		let alpha = u32::from(pixel[3]);

		for channel in 0..3 {
			pixel[channel] =
				((u32::from(pixel[channel]) * alpha + 255 * (255 - alpha)) / 255) as u8;
		}
	}

	let mut data = Cursor::new(Vec::new());

	JpegEncoder::new_with_quality(&mut data, quality.max(1))
		.encode_image(&DynamicImage::ImageRgba8(pixels).into_rgb8())
		.map_err(|_| DeviceError::Io)?;

	Ok(json!({
		"name": path.file_stem().map_or_else(|| "image".into(), |name| name.to_string_lossy()),
		"type": "image/jpeg",
		"originalWidth": original_width,
		"originalHeight": original_height,
		"data": BASE64_STANDARD.encode(data.into_inner()),
	}))
}

/// 画像か動画を「ピクチャ」フォルダに保存し、付けたファイル名を `id` にする。
fn save(args: &Value) -> Result<Value, DeviceError> {
	let data = args["data"]
		.as_str()
		.and_then(|text| BASE64_STANDARD.decode(text).ok())
		.filter(|data| !data.is_empty())
		.ok_or(DeviceError::Invalid)?;
	let extension = if args["kind"] == "video" {
		let wanted: String = args["extension"]
			.as_str()
			.unwrap_or("mp4")
			.chars()
			.filter(char::is_ascii_alphanumeric)
			.take(8)
			.collect();

		if wanted.is_empty() {
			"mp4".to_owned()
		} else {
			wanted
		}
	} else {
		let format = image::guess_format(&data).map_err(|_| DeviceError::Invalid)?;

		format
			.extensions_str()
			.first()
			.copied()
			.unwrap_or("img")
			.to_owned()
	};
	let folder = pictures().ok_or(DeviceError::Unavailable)?;

	std::fs::create_dir_all(&folder).map_err(|_| DeviceError::Io)?;

	let time = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |time| time.as_millis());

	// 同じ名前のファイルは上書きしない。
	for index in 0..100 {
		let name = format!("ruvo-{time}-{index}.{extension}");
		let file = std::fs::OpenOptions::new()
			.write(true)
			.create_new(true)
			.open(folder.join(&name));

		match file {
			Ok(mut file) => {
				if file.write_all(&data).is_err() {
					// 書きかけの壊れたファイルを「ピクチャ」に残さない。Windows は閉じてから消す。
					drop(file);
					let _ = std::fs::remove_file(folder.join(&name));

					return Err(DeviceError::Io);
				}

				return Ok(json!({ "id": name }));
			}
			Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
			Err(_) => return Err(DeviceError::Io),
		}
	}

	Err(DeviceError::Io)
}

/// 「ピクチャ」フォルダ。OneDrive などに移されていれば、その場所になる。
#[cfg(windows)]
fn pictures() -> Option<PathBuf> {
	use std::os::windows::ffi::OsStringExt;

	use windows_sys::Win32::System::Com::CoTaskMemFree;
	use windows_sys::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath};

	let mut text = std::ptr::null_mut();
	// SAFETY: 引数は有効な番号と書き込み先で、利用者は今のプロセスの持ち主。
	let status =
		unsafe { SHGetKnownFolderPath(&FOLDERID_Pictures, 0, std::ptr::null_mut(), &mut text) };
	let path = (status >= 0 && !text.is_null()).then(|| {
		let mut length = 0;

		// SAFETY: 成功した文字列は NUL で終わるので、そこまでを読む。
		unsafe {
			while *text.add(length) != 0 {
				length += 1;
			}

			std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, length)).into()
		}
	});

	// SAFETY: OS が確保した領域は、失敗しても一度だけ返す。null も渡せる。
	unsafe { CoTaskMemFree(text.cast()) };
	path
}

/// 「ピクチャ」フォルダ。XDG の設定があれば、その場所にする。
#[cfg(not(windows))]
fn pictures() -> Option<PathBuf> {
	let home = PathBuf::from(std::env::var_os("HOME")?);
	let config =
		std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
	let found = std::fs::read_to_string(config.join("user-dirs.dirs"))
		.ok()
		.and_then(|text| xdg_pictures(&text, &home));

	Some(found.unwrap_or_else(|| home.join("Pictures")))
}

/// `user-dirs.dirs` の `XDG_PICTURES_DIR="$HOME/..."` を読む。
#[cfg(not(windows))]
fn xdg_pictures(text: &str, home: &std::path::Path) -> Option<PathBuf> {
	let value = text
		.lines()
		.find_map(|line| line.trim().strip_prefix("XDG_PICTURES_DIR="))?
		.trim_matches('"');
	let path = match value.strip_prefix("$HOME/") {
		Some(rest) if !rest.is_empty() => home.join(rest),
		_ => PathBuf::from(value),
	};

	path.is_absolute().then_some(path)
}

#[cfg(all(test, not(windows)))]
mod tests {
	use super::*;

	/// XDG の設定は、ホームからの相対と絶対の両方を読む。
	#[test]
	fn reads_the_xdg_pictures_folder() {
		let home = std::path::Path::new("/home/someone");

		assert_eq!(
			xdg_pictures("XDG_PICTURES_DIR=\"$HOME/画像\"\n", home),
			Some(home.join("画像"))
		);
		assert_eq!(
			xdg_pictures("XDG_PICTURES_DIR=\"/data/pictures\"", home),
			Some(PathBuf::from("/data/pictures"))
		);
		assert_eq!(xdg_pictures("XDG_PICTURES_DIR=\"$HOME/\"", home), None);
	}
}
