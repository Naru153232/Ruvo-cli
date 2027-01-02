//! 利用者が選んだファイルを読み、書き出す前の一時ファイルを作る。

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use ruvo_platform::{DeviceError, FILE_BYTES, PickedFile, ServiceReply};

/// 上限を超える内容は読み込まない。
pub fn read(path: &Path) -> Result<ServiceReply, DeviceError> {
	let name = path
		.file_name()
		.map(|name| name.to_string_lossy().into_owned())
		.ok_or(DeviceError::Io)?;
	let mut data = Vec::new();

	fs::File::open(path)
		.map_err(|_| DeviceError::Io)?
		.take(FILE_BYTES as u64 + 1)
		.read_to_end(&mut data)
		.map_err(|_| DeviceError::Io)?;

	if data.len() > FILE_BYTES {
		return Err(DeviceError::TooLarge);
	}

	Ok(ServiceReply::File(PickedFile { name, data }))
}

/// 書き出しの画面に渡すため、依頼ごとの場所に一件を置く。名前は Engine が検査済み。
pub fn temporary(token: u64, name: &str, data: &[u8]) -> Result<PathBuf, DeviceError> {
	let folder = std::env::temp_dir().join(format!("ruvo-export-{}-{token}", std::process::id()));
	let path = folder.join(name);

	fs::create_dir_all(&folder).map_err(|_| DeviceError::Io)?;

	if fs::write(&path, data).is_err() {
		// 呼び出し元にはパスが渡らないので、書きかけの内容はここで消す。
		discard(&path);
		return Err(DeviceError::Io);
	}

	Ok(path)
}

/// 画面が閉じた後に、置いた内容を消す。
pub fn discard(path: &Path) {
	if let Some(folder) = path.parent() {
		// 消せなくても OS が一時領域を片付ける。
		let _ = fs::remove_dir_all(folder);
	}
}
