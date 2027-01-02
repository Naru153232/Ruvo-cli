//! OS のファイル選択の画面を、別のスレッドで開く。Linux は XDG デスクトップポータルを使う。
//!
//! 主な機能
//! - 利用者が選んだ一件の読み込み
//! - 利用者が選んだ場所への書き出し
//!
//! 画面は、アプリのウィンドウに結び付けない。

use std::io::{Read, Write};
use std::path::Path;

use ruvo_platform::{DeviceError, FILE_BYTES, PickKind, PickedFile, ServiceReply, ServiceRequest};

use crate::native::{Outcome, deliver};

/// 画面を開く。
pub(crate) fn start(token: u64, request: ServiceRequest) -> Result<(), DeviceError> {
	std::thread::Builder::new()
		.name("ruvo-picker".to_owned())
		.spawn(move || deliver(Outcome::Reply(token, run(token, request))))
		.map(|_| ())
		.map_err(|_| DeviceError::Io)
}

/// 選択の結果を返す。何も選ばずに閉じたら中止とする。
fn run(token: u64, request: ServiceRequest) -> Result<ServiceReply, DeviceError> {
	match request {
		ServiceRequest::PickFile(kind) => {
			let dialog = rfd::FileDialog::new();
			let dialog = match kind {
				PickKind::Any => dialog,
				PickKind::Image => {
					dialog.add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
				}
				PickKind::Text => dialog.add_filter("Text", &["txt", "md", "csv", "json"]),
			};
			let path = dialog.pick_file().ok_or(DeviceError::Cancelled)?;
			let file = std::fs::File::open(&path).map_err(|_| DeviceError::Io)?;
			let mut data = Vec::new();

			file.take(FILE_BYTES as u64 + 1)
				.read_to_end(&mut data)
				.map_err(|_| DeviceError::Io)?;

			if data.len() > FILE_BYTES {
				return Err(DeviceError::TooLarge);
			}

			let name = path
				.file_name()
				.map(|name| name.to_string_lossy().into_owned())
				.unwrap_or_default();

			Ok(ServiceReply::File(PickedFile { name, data }))
		}
		ServiceRequest::ExportFile { name, data } => {
			let path = rfd::FileDialog::new()
				.set_file_name(name)
				.save_file()
				.ok_or(DeviceError::Cancelled)?;

			export(&path, token, &data).map_err(|_| DeviceError::Io)?;
			Ok(ServiceReply::Done)
		}
		_ => Err(DeviceError::Unavailable),
	}
}

/// 選ばれた場所に書き出す。途中で失敗しても、前からあるファイルは壊さない。
///
/// 同じフォルダーに書き終えてから差し替える。そこに別のファイルを作れない場所
/// (サンドボックスが一件だけを見せる場合など) や、通常のファイル以外には、直接書く。
fn export(path: &Path, token: u64, data: &[u8]) -> std::io::Result<()> {
	// リンクを選んだときは、リンクを残して、指している先を差し替える。
	let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
	let previous = std::fs::symlink_metadata(&target).ok();
	let replaceable = previous
		.as_ref()
		.is_none_or(|meta| meta.is_file() && !meta.permissions().readonly());
	let temporary =
		target.with_file_name(format!(".ruvo-export-{}-{token}.tmp", std::process::id()));
	let created = replaceable.then(|| std::fs::File::create_new(&temporary));

	let Some(Ok(mut file)) = created else {
		return std::fs::write(path, data);
	};

	let result = (|| {
		file.write_all(data)?;

		if let Some(meta) = &previous {
			file.set_permissions(meta.permissions())?;
		}

		file.sync_all()?;
		drop(file);
		std::fs::rename(&temporary, &target)
	})();

	if result.is_err() {
		// 消せなくても、元のファイルは残っている。
		let _ = std::fs::remove_file(&temporary);
	}

	result
}
