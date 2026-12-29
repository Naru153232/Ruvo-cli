//! 配布ビルドで作ったアプリのネイティブコードを、入力が同じ間だけ使い回す。
//!
//! 主な機能
//! - ソース、引数、コンパイラの版、CLI 本体からキーを作る。どれかが変われば作り直す
//! - 保存した内容を読み出すたびに照合し、壊れていれば作り直す
//! - 種類ごとに新しいものだけを残す
//!
//! 保存先は `$RUVO_HOME/native/<種類>/<キー>/`。同じ内容のアプリは保存結果を共有する。
//! 署名のような毎回必要な工程は、コピーした後に呼び出し元が行う。

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

/// 種類ごとに残す数。シミュレーター、実機、複数のアプリを行き来しても当たるようにする。
const KEEP: usize = 16;
/// 保存した内容の照合値を書くファイル。
const DIGEST: &str = "digest";
/// 保存した内容を置くフォルダー。
const OUTPUT: &str = "out";

/// 成果物を変える入力のハッシュ。
pub struct Key(Sha256);

impl Key {
	/// CLI を作り直すと組み立て方も変わり得るので、実行ファイル本体を必ず含める。
	pub fn new() -> Result<Self> {
		let mut key = Self(Sha256::new());
		let program = std::env::current_exe().context("Cannot locate the CLI")?;

		key.file(&program)?;
		Ok(key)
	}

	/// 長さを先に書いて、区切りがずれた別の入力が同じ値にならないようにする。
	pub fn feed(&mut self, data: impl AsRef<[u8]>) {
		let data = data.as_ref();

		self.0.update((data.len() as u64).to_le_bytes());
		self.0.update(data);
	}

	/// ファイルの名前と中身を含める。
	pub fn file(&mut self, path: &Path) -> Result<()> {
		let data = fs::read(path).with_context(|| format!("Cannot read {}", path.display()))?;

		self.feed(path.file_name().map_or(&[][..], OsStr::as_encoded_bytes));
		self.feed(data);
		Ok(())
	}

	/// 道具の版や前処理の結果を含める。失敗した出力は同じ入力とみなさない。
	pub fn output(&mut self, command: &mut Command, help: &str) -> Result<()> {
		let program = command.get_program().to_string_lossy().into_owned();
		let result = command
			.output()
			.with_context(|| format!("Cannot run {program}. {help}"))?;

		ensure!(
			result.status.success(),
			"Cannot compile native code ({program})\n{}{}",
			String::from_utf8_lossy(&result.stdout),
			String::from_utf8_lossy(&result.stderr).trim_end()
		);
		self.feed(&result.stdout);
		Ok(())
	}

	/// Swift のコンパイラと Apple の SDK の版を含める。
	pub fn apple(&mut self, sdk: &str) -> Result<()> {
		for args in [&["swiftc", "--version"][..], &["--show-sdk-build-version"]] {
			self.output(
				Command::new("xcrun").args(["--sdk", sdk]).args(args),
				"Install Xcode",
			)?;
		}

		Ok(())
	}

	/// フォルダー名に使う文字列。
	fn finish(self) -> String {
		format!("{:x}", self.0.finalize())
	}
}

/// 同じキーの結果があれば `destination` にコピーし、なければ `build` で作って保存する。
///
/// `build` は渡されたフォルダーにファイルを作る。保存先が使えないときは、直接作る。
pub fn reuse(
	kind: &str,
	key: Key,
	destination: &Path,
	build: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
	fs::create_dir_all(destination)?;
	let Ok(parent) = folder(kind) else {
		return build(destination);
	};

	reuse_in(&parent, kind, key, destination, build)
}

/// `reuse` の本体。`parent` は種類ごとの保存先。
fn reuse_in(
	parent: &Path,
	kind: &str,
	key: Key,
	destination: &Path,
	build: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
	let entry = parent.join(key.finish());

	if valid(&entry) {
		eprintln!("Reusing the previously built native code ({kind})");
		touch(&entry);
		return copy(&entry.join(OUTPUT), destination);
	}

	let work = tempfile::Builder::new()
		.prefix(".tmp-")
		.tempdir_in(parent)?;
	let output = work.path().join(OUTPUT);

	fs::create_dir(&output)?;
	build(&output)?;
	copy(&output, destination)?;
	let (_, digest) = crate::cache::fingerprint(&output)?;

	fs::write(work.path().join(DIGEST), digest)?;
	// 壊れた古い内容は置き換える。同時に作られた場合は、先に置かれた方を残す。
	if !valid(&entry) {
		let _ = fs::remove_dir_all(&entry);
		let _ = fs::rename(work.path(), &entry);
	}

	prune(parent);
	Ok(())
}

/// 種類ごとの保存先を用意する。
fn folder(kind: &str) -> Result<PathBuf> {
	let path = crate::cache::ruvo_home()?.join("native").join(kind);

	fs::create_dir_all(&path)?;
	Ok(path)
}

/// 保存したときと同じ内容か。
fn valid(entry: &Path) -> bool {
	let Ok(expected) = fs::read_to_string(entry.join(DIGEST)) else {
		return false;
	};

	crate::cache::fingerprint(&entry.join(OUTPUT)).is_ok_and(|(_, actual)| actual == expected)
}

/// 中身を一つずつ、同じ名前でコピーする。
fn copy(from: &Path, to: &Path) -> Result<()> {
	for entry in fs::read_dir(from)? {
		let entry = entry?;
		let target = to.join(entry.file_name());

		crate::cache::copy_artifact(&entry.path(), &target)?;
	}

	Ok(())
}

/// 使った時刻を残して、よく使うものが先に消えないようにする。
fn touch(entry: &Path) {
	if let Ok(file) = fs::File::options().write(true).open(entry.join(DIGEST)) {
		let _ = file.set_modified(SystemTime::now());
	}
}

/// 新しく使ったものから `KEEP` 件を残す。作成中のフォルダーには触れない。
fn prune(parent: &Path) {
	let Ok(entries) = fs::read_dir(parent) else {
		return;
	};
	let mut saved: Vec<(SystemTime, PathBuf)> = entries
		.flatten()
		.filter_map(|entry| {
			let path = entry.path();
			let used = path.join(DIGEST).metadata().ok()?.modified().ok()?;

			(!entry.file_name().to_string_lossy().starts_with('.')).then_some((used, path))
		})
		.collect();

	saved.sort_by(|a, b| b.cmp(a));

	for (_, path) in saved.into_iter().skip(KEEP) {
		let _ = fs::remove_dir_all(path);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 同じ入力では作り直さず、入力の変更と保存内容の破損では作り直す。
	#[test]
	fn rebuilds_only_when_needed() -> Result<()> {
		let base = tempfile::tempdir()?;
		let store = base.path().join("store");
		let mut built = 0;
		let mut run = |input: &str, name: &str| -> Result<String> {
			let mut key = Key::new()?;
			let output = base.path().join(name);

			key.feed(input);
			fs::create_dir(&output)?;
			reuse_in(&store, "test", key, &output, |stage| {
				built += 1;
				fs::write(stage.join("library"), input)?;
				Ok(())
			})?;
			Ok(fs::read_to_string(output.join("library"))?)
		};

		fs::create_dir(&store)?;
		assert_eq!(run("a", "first")?, "a");
		assert_eq!(run("a", "same")?, "a");
		assert_eq!(run("b", "changed")?, "b");

		for entry in fs::read_dir(&store)? {
			fs::write(entry?.path().join(OUTPUT).join("library"), "broken")?;
		}

		assert_eq!(run("a", "repaired")?, "a");
		assert_eq!(built, 3);
		Ok(())
	}
}
