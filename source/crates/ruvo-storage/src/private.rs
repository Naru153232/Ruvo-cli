//! アプリ専用の保存領域の作成、排他制御、上限付きの読込と差し替え。

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use ruvo_platform::{StorageError as Error, StorageOp, StorageResult};

/// ほかの画面やプロセスの短い書き込みが終わるのを待つ上限と、確かめる間隔。
const LOCK_WAIT: Duration = Duration::from_millis(250);
const LOCK_INTERVAL: Duration = Duration::from_millis(5);

/// プラットフォーム固有のエラー情報やファイル名はプロセス外に出さない。
pub(super) fn io_error(error: io::Error) -> Error {
	match error.kind() {
		ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Error::Denied,
		ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Error::TooLarge,
		_ => Error::Io,
	}
}

/// 親の下に専用ディレクトリを一階層だけ作り、シンボリックリンクを拒否する。
pub(super) fn directory(parent: &Path, name: &str) -> Result<PathBuf, Error> {
	let path = parent.join(name);
	#[cfg_attr(not(unix), allow(unused_mut))]
	let mut builder = fs::DirBuilder::new();

	#[cfg(unix)]
	{
		use std::os::unix::fs::DirBuilderExt;
		builder.mode(0o700);
	}

	match builder.create(&path) {
		Ok(()) => {}
		Err(error) if error.kind() == ErrorKind::AlreadyExists => {
			if !fs::symlink_metadata(&path).map_err(io_error)?.is_dir() {
				return Err(Error::Denied);
			}
		}
		Err(error) => return Err(io_error(error)),
	}

	Ok(path)
}

/// 領域内の通常ファイルだけを開く。リンクやデバイスには読み書きしない。
pub(super) fn exists(path: &Path) -> Result<bool, Error> {
	match fs::symlink_metadata(path) {
		Ok(meta) if meta.is_file() => {
			#[cfg(unix)]
			{
				use std::os::unix::fs::MetadataExt;

				if meta.nlink() != 1 {
					return Err(Error::Denied);
				}
			}
			Ok(true)
		}
		Ok(_) => Err(Error::Denied),
		Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
		Err(error) => Err(io_error(error)),
	}
}

/// 使用中なら少しだけ待つ。開き直した直後は、前の画面が最後の保存を終えていないことがある。
fn wait_lock(path: &Path, cancelled: &AtomicBool) -> Result<File, Error> {
	let start = Instant::now();

	loop {
		match lock(path) {
			Err(Error::Busy) if start.elapsed() < LOCK_WAIT => {
				check(cancelled)?;
				thread::sleep(LOCK_INTERVAL);
			}
			result => return result,
		}
	}
}

/// 同じアプリの別ウィンドウや別プロセスとの書き込み競合を避ける。
fn lock(path: &Path) -> Result<File, Error> {
	let present = exists(path)?;
	let file = OpenOptions::new()
		.read(true)
		.write(true)
		.create_new(!present)
		.open(path)
		.map_err(|e| match e.kind() {
			ErrorKind::AlreadyExists => Error::Busy,
			_ => io_error(e),
		})?;

	file.try_lock().map_err(|e| match e {
		fs::TryLockError::WouldBlock => Error::Busy,
		fs::TryLockError::Error(error) => io_error(error),
	})?;
	Ok(file)
}

/// 保存されているサイズを信用せず、上限を一バイト超えたら読み込みを止める。
#[cfg(any(feature = "settings", feature = "files"))]
pub(super) fn read(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, Error> {
	use std::io::Read;

	if !exists(path)? {
		return Ok(None);
	}

	let mut bytes = Vec::new();

	File::open(path)
		.map_err(io_error)?
		.take(limit as u64 + 1)
		.read_to_end(&mut bytes)
		.map_err(io_error)?;

	if bytes.len() > limit {
		return Err(Error::Corrupt);
	}

	Ok(Some(bytes))
}

/// 中止要求を処理する。確定後の更新を巻き戻すことはしない。
pub(super) fn check(cancelled: &AtomicBool) -> Result<(), Error> {
	if cancelled.load(Ordering::Acquire) {
		return Err(Error::Cancelled);
	}

	Ok(())
}

/// 同じディレクトリに全体を書き終えてからファイルを差し替える。
#[cfg(any(feature = "settings", feature = "files", test))]
pub(super) fn replace(path: &Path, bytes: &[u8], cancelled: &AtomicBool) -> Result<(), Error> {
	use std::io::Write;
	let staging = path.with_file_name("write-v1.pending");

	// 領域ごとのロック取得後なので、残っていれば前回の中断で残った一時ファイル。
	if exists(&staging)? {
		fs::remove_file(&staging).map_err(io_error)?;
	}

	let mut file = File::create_new(&staging).map_err(io_error)?;
	let result = (|| {
		file.write_all(bytes).map_err(io_error)?;
		file.sync_all().map_err(io_error)?;
		drop(file);
		check(cancelled)?;
		fs::rename(&staging, path).map_err(io_error)
	})();

	if result.is_err() {
		let _ = fs::remove_file(staging);
	}

	result
}

/// 作業スレッドで同じ領域のロックを取得してから、各形式の操作を実行する。
pub(super) fn execute(
	base: &Path,
	scope: &str,
	op: StorageOp,
	cancelled: &AtomicBool,
) -> StorageResult {
	check(cancelled)?;
	fs::create_dir_all(base).map_err(io_error)?;
	let root = directory(base, "RuvoStorage")?;
	let folder = directory(&root, scope)?;
	let _guard = wait_lock(&folder.join("store.lock"), cancelled)?;

	match op {
		#[cfg(feature = "files")]
		StorageOp::File(file) => super::files::execute(&folder, file, cancelled),
		#[cfg(feature = "settings")]
		op => super::file::execute(&folder, op, cancelled),
		#[cfg(not(feature = "settings"))]
		_ => Err(Error::Unavailable),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 新しいファイルを書き終えた後でも、差し替える前の中止で元ファイルを保つ。
	#[test]
	fn cancelled_before_rename() {
		let temp = tempfile::tempdir().unwrap();
		let path = temp.path().join("test.txt");

		fs::write(&path, b"original").unwrap();
		let cancelled = AtomicBool::new(true);

		assert_eq!(replace(&path, b"new", &cancelled), Err(Error::Cancelled));
		assert_eq!(fs::read(path).unwrap(), b"original");
		assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
	}

	/// ロック中の別プロセスを待ち続けず、解放後には再度取得できる。
	#[test]
	fn reports_contention() {
		let temp = tempfile::tempdir().unwrap();
		let path = temp.path().join("store.lock");
		let owner = lock(&path).unwrap();

		assert!(matches!(lock(&path), Err(Error::Busy)));
		drop(owner);
		assert!(lock(&path).is_ok());
	}

	/// 短い競合は待って通し、長く続く競合と中止は待ち続けない。
	#[test]
	fn waits_for_short_contention() {
		let temp = tempfile::tempdir().unwrap();
		let path = temp.path().join("store.lock");
		let owner = lock(&path).unwrap();
		let active = AtomicBool::new(false);

		assert!(matches!(wait_lock(&path, &active), Err(Error::Busy)));
		assert!(matches!(
			wait_lock(&path, &AtomicBool::new(true)),
			Err(Error::Cancelled)
		));
		let release = thread::spawn(move || {
			thread::sleep(Duration::from_millis(30));
			drop(owner);
		});

		assert!(wait_lock(&path, &active).is_ok());
		release.join().unwrap();
	}
}
