//! OS のファイル選択の画面を、別のスレッドで開く。Linux は XDG デスクトップポータルを使う。
//!
//! 主な機能
//! - 利用者が選んだ一件の読み込み
//! - 利用者が選んだ場所への書き出し
//!
//! 画面は、アプリのウィンドウに結び付けない。

use std::io::Read;

use ruvo_platform::{DeviceError, FILE_BYTES, PickKind, PickedFile, ServiceReply, ServiceRequest};

use crate::native::{Outcome, deliver};

/// 画面を開く。
pub(crate) fn start(token: u64, request: ServiceRequest) -> Result<(), DeviceError> {
	std::thread::Builder::new()
		.name("ruvo-picker".to_owned())
		.spawn(move || deliver(Outcome::Reply(token, run(request))))
		.map(|_| ())
		.map_err(|_| DeviceError::Io)
}

/// 選択の結果を返す。何も選ばずに閉じたら中止とする。
fn run(request: ServiceRequest) -> Result<ServiceReply, DeviceError> {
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

			std::fs::write(path, data).map_err(|_| DeviceError::Io)?;
			Ok(ServiceReply::Done)
		}
		_ => Err(DeviceError::Unavailable),
	}
}
