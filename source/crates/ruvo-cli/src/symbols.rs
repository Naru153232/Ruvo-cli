//! 配布した版のエラーを調べるための情報を、配布物とは別のフォルダーに置く。
//!
//! `application.js.map` は JS の位置を元のファイルと行に戻す対応表、`build.json` はどの配布物の
//! ものかを確かめるための大きさと SHA-256 の一覧。元のソースの中身、絶対パス、環境変数、
//! 署名の情報は書かない。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::output::Output;

/// 配布先と重なる場所を断り、同じ手順で置き換えられる出力を用意する。
pub fn prepare(root: &Path, symbols: &Path, output: &Path) -> Result<Output> {
	ensure!(
		!symbols.starts_with(output) && !output.starts_with(symbols),
		"Choose a --symbols folder outside the output so it is not distributed"
	);

	Output::new(root, symbols)
}

/// 組み立てと署名を終えた配布物 `staging` を調べ、対応表と一緒に `folder` に書く。
///
/// `build` は版や対象など、配布物を区別する項目。
pub fn write(folder: &Path, staging: &Path, map: &str, mut build: Value) -> Result<()> {
	let mut files = Vec::new();

	collect(staging, staging, &mut files)?;
	files.sort_by(|left, right| left.0.cmp(&right.0));
	build["files"] = files
		.into_iter()
		.map(|(path, bytes, digest)| json!({ "path": path, "bytes": bytes, "sha256": digest }))
		.collect();

	fs::create_dir(folder)?;
	fs::write(folder.join("application.js.map"), map)?;
	fs::write(
		folder.join("build.json"),
		serde_json::to_string_pretty(&build)? + "\n",
	)?;
	Ok(())
}

/// 通常のファイルを、配布先からの相対パスで集める。macOS の署名が作るリンクはたどらない。
fn collect(root: &Path, folder: &Path, files: &mut Vec<(String, u64, String)>) -> Result<()> {
	for entry in fs::read_dir(folder)? {
		let entry = entry?;
		let path: PathBuf = entry.path();
		let kind = entry.file_type()?;

		if kind.is_dir() {
			collect(root, &path, files)?;
			continue;
		}

		if !kind.is_file() {
			continue;
		}

		let mut hash = Sha256::new();
		let bytes = std::io::copy(&mut fs::File::open(&path)?, &mut hash)?;
		let name = (path.strip_prefix(root)?.to_str())
			.context("File name is not valid UTF-8")?
			.replace('\\', "/");

		files.push((name, bytes, format!("{:x}", hash.finalize())));
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 配布先の中や、配布先を含む場所には作らない。
	#[test]
	fn symbols_stay_outside_the_package() {
		let root = tempfile::tempdir().unwrap();
		let try_path =
			|symbols: &str| prepare(root.path(), Path::new(symbols), Path::new("dist/web"));

		for inside in ["dist/web", "dist/web/symbols", "dist", "../out"] {
			assert!(try_path(inside).is_err(), "{inside}");
		}

		assert!(try_path("dist/web-symbols").is_ok());
	}

	/// 内容の照合に必要な値だけを、決まった順に書く。
	#[test]
	fn lists_every_file_with_its_digest() {
		let root = tempfile::tempdir().unwrap();
		let staging = root.path().join("new");
		let folder = root.path().join("symbols");

		fs::create_dir_all(staging.join("b")).unwrap();
		fs::write(staging.join("b/two"), "").unwrap();
		fs::write(staging.join("a"), "abc").unwrap();
		write(&folder, &staging, "{}", json!({ "version": "1.0.0" })).unwrap();

		let text = fs::read_to_string(folder.join("build.json")).unwrap();
		let build: Value = serde_json::from_str(&text).unwrap();

		assert_eq!(build["version"], "1.0.0");
		assert_eq!(build["files"][0]["path"], "a");
		assert_eq!(build["files"][0]["bytes"], 3);
		assert_eq!(
			build["files"][0]["sha256"],
			"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
		);
		assert_eq!(build["files"][1]["path"], "b/two");
		assert!(!text.contains(root.path().to_str().unwrap()));
	}
}
