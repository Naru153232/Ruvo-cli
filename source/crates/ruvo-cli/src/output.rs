//! 前回生成したままの出力だけを置き換える。作成途中のファイルは配布先の隣で管理する。

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tempfile::TempDir;

use crate::cache::fingerprint;

/// 一時ファイルとロックの寿命をビルドの終わりまで保つ。
pub(crate) struct Output {
	path: PathBuf,
	record: PathBuf,
	tray: TempDir,
	_lock: OutputLock,
}

/// 他スレッドで子プロセスを生成中でも、公開の終了時点で明示的にロックを解放する。
struct OutputLock(File);

impl Drop for OutputLock {
	/// 子が一時的に同じファイル記述を持つ場合、close だけでは解放が遅れることがある。
	fn drop(&mut self) {
		let _ = self.0.unlock();
	}
}

impl Output {
	/// アプリ外へのパスと既存のリンクを拒み、同じ場所への同時出力を防ぐ。
	pub(crate) fn new(root: &Path, relative: &Path) -> Result<Self> {
		ensure!(
			relative
				.components()
				.all(|c| matches!(c, Component::Normal(_))),
			"The output must be a relative path inside the project"
		);
		let name = relative
			.file_name()
			.and_then(|s| s.to_str())
			.context("Invalid output name")?;
		let mut parent = root.to_owned();

		for part in relative
			.parent()
			.context("The output is empty")?
			.components()
		{
			parent.push(part);

			if let Err(e) = fs::create_dir(&parent)
				&& e.kind() != ErrorKind::AlreadyExists
			{
				return Err(e.into());
			}

			ensure!(
				parent.symlink_metadata()?.is_dir(),
				"Links cannot be used in the parents of the output"
			);
		}

		let lock_path = parent.join(format!(".{name}.ruvo-lock"));

		if let Ok(meta) = lock_path.symlink_metadata() {
			ensure!(meta.is_file(), "Invalid lock file");
		}

		let lock = File::options()
			.read(true)
			.write(true)
			.create(true)
			.truncate(false)
			.open(lock_path)?;

		lock.try_lock()
			.context("Another build is writing to the same place")?;
		let tray = tempfile::Builder::new()
			.prefix(".ruvo-")
			.tempdir_in(&parent)?;
		let output = Self {
			path: parent.join(name),
			record: parent.join(format!(".{name}.ruvo-sha256")),
			tray,
			_lock: OutputLock(lock),
		};

		output.check()?;
		Ok(output)
	}

	/// 既存の成果物にファイル追加や手編集があった場合は、そのまま残す。
	fn check(&self) -> Result<bool> {
		let previous = match self.record.symlink_metadata() {
			Ok(meta) if meta.is_file() && meta.len() == 64 => {
				Some(fs::read_to_string(&self.record)?)
			}
			Err(e) if e.kind() == ErrorKind::NotFound => None,
			_ => bail!("Cannot verify the output record. Choose another output"),
		};

		match self.path.symlink_metadata() {
			Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
			Ok(meta)
				if meta.is_dir()
					&& previous.is_some()
					&& Some(fingerprint(&self.path)?.1) == previous =>
			{
				Ok(true)
			}
			_ => bail!(
				"{} has unmanaged or modified files. Choose another --out-dir",
				self.path.display()
			),
		}
	}

	/// 直前のビルドから変わっていない出力だけを、移動してから削除する。
	pub(super) fn remove(self, dry_run: bool) -> Result<()> {
		ensure!(self.check()?, "There is no output");

		if dry_run {
			println!("To delete: {}", self.path.display());
			return Ok(());
		}

		let old = self.tray.path().join("old");

		fs::rename(&self.path, &old)?;

		if let Err(error) = fs::remove_file(&self.record) {
			if fs::rename(&old, &self.path).is_err() {
				bail!(
					"Cannot restore the output. Check the backup at {}",
					self.tray.keep().display()
				);
			}

			return Err(error.into());
		}

		self.tray.close()?;
		println!("Deleted {}", self.path.display());
		Ok(())
	}

	/// 組み立て中のファイルだけを置く未作成のパス。
	pub(super) fn staging(&self) -> PathBuf {
		self.tray.path().join("new")
	}

	/// 完成してから入れ替える。記録の更新に失敗したときも元のディレクトリを戻す。
	pub(super) fn publish(self) -> Result<(u64, PathBuf)> {
		let staged = self.staging();

		ensure!(
			staged.symlink_metadata()?.is_dir(),
			"The output directory is missing"
		);
		let (size, digest) = fingerprint(&staged)?;
		let mut record = tempfile::NamedTempFile::new_in(self.tray.path())?;

		record.write_all(digest.as_bytes())?;
		record.as_file().sync_all()?;
		let old = self.tray.path().join("old");
		let replace = self.check()?;

		if replace {
			fs::rename(&self.path, &old)?;
		}

		let mut installed = false;
		let result = (|| -> Result<()> {
			fs::rename(&staged, &self.path)?;
			installed = true;
			record.persist(&self.record)?;
			Ok(())
		})();

		if let Err(error) = result {
			if (installed && fs::rename(&self.path, &staged).is_err())
				|| (replace && fs::rename(&old, &self.path).is_err())
			{
				bail!(
					"Cannot restore the output. Check the backup at {}. {error:#}",
					self.tray.keep().display()
				);
			}

			return Err(error);
		}

		Ok((size, self.path))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 生成済みのものは更新し、ユーザーの既存ファイルは維持する。
	#[test]
	fn replace_only_own_unchanged_files() -> Result<()> {
		let base = tempfile::tempdir()?;
		let root = base.path();
		let path = Path::new("dist/web");

		for body in ["first", "next"] {
			let output = Output::new(root, path)?;

			assert!(Output::new(root, path).is_err());
			fs::create_dir(output.staging())?;
			fs::write(output.staging().join("index.html"), body)?;
			output.publish()?;
			assert_eq!(
				fs::read_to_string(root.join(path).join("index.html"))?,
				body
			);
		}

		let output = Output::new(root, path)?;

		fs::create_dir(output.staging())?;
		let custom = root.join(path).join("original");

		fs::write(&custom, "user")?;
		assert!(output.publish().is_err());
		assert!(Output::new(root, path).is_err());
		assert!(Output::new(root, Path::new("dist")).is_err());
		assert_eq!(fs::read_to_string(custom)?, "user");
		Ok(())
	}

	/// 親をたどる名前やシンボリックリンクからプロジェクト外へ出力しない。
	#[test]
	fn reject_traversal_and_links() -> Result<()> {
		let root = tempfile::tempdir()?;

		for path in [".", "", "../escape", "/absolute", "dist/../src"] {
			assert!(Output::new(root.path(), Path::new(path)).is_err());
		}

		#[cfg(unix)]
		{
			let other = tempfile::tempdir()?;

			std::os::unix::fs::symlink(other.path(), root.path().join("link"))?;

			for path in ["link", "link/sub"] {
				assert!(Output::new(root.path(), Path::new(path)).is_err());
			}

			assert_eq!(other.path().read_dir()?.count(), 0);
		}
		Ok(())
	}
}
