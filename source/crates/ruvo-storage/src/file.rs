//! 1 領域を一つの JSON 辞書で管理する。キーをファイル名やパスとして解釈しない。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::private::{check, read, replace};
use ruvo_platform::{StorageError as Error, StorageOp, StorageResult};

const MAX_BYTES: usize = 1024 * 1024;
const MAX_KEYS: usize = 256;
const FILE: &str = "settings-v1.json";
type Settings = BTreeMap<String, String>;

/// 壊れた既存ファイルや異なる形式の内容は空の辞書とみなさず、呼び出し元に伝える。
fn load(path: &Path) -> Result<Settings, Error> {
	let Some(bytes) = read(path, MAX_BYTES)? else {
		return Ok(Settings::new());
	};
	let settings: Settings = serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt)?;

	if settings.len() > MAX_KEYS
		|| settings
			.iter()
			.any(|(key, value)| StorageOp::validate_pair(key, value).is_err())
	{
		return Err(Error::Corrupt);
	}

	Ok(settings)
}

/// 同じディレクトリに全体を書き終えてからファイルを差し替える。
fn save(path: &Path, settings: &Settings, cancelled: &AtomicBool) -> Result<(), Error> {
	if settings.len() > MAX_KEYS {
		return Err(Error::TooLarge);
	}

	let bytes = serde_json::to_vec(settings).map_err(|_| Error::Io)?;

	if bytes.len() > MAX_BYTES {
		return Err(Error::TooLarge);
	}

	replace(path, &bytes, cancelled)
}

/// 読み取りも含めて辞書の状態を毎回確認する。
pub(super) fn execute(folder: &Path, op: StorageOp, cancelled: &AtomicBool) -> StorageResult {
	let path = folder.join(FILE);
	let mut settings = load(&path)?;

	check(cancelled)?;

	match op {
		StorageOp::File(_) => return Err(Error::Unavailable),
		StorageOp::Get(key) => return Ok(settings.remove(&key)),
		StorageOp::Set(key, value) => {
			if settings.get(&key) == Some(&value) {
				return Ok(None);
			}

			settings.insert(key, value);
		}
		StorageOp::Remove(key) => {
			if settings.remove(&key).is_none() {
				return Ok(None);
			}
		}
	}

	save(&path, &settings, cancelled)?;
	Ok(None)
}
