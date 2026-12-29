//! yarn の Plug'n'Play (yarn 2 以降の初期設定) への対応。
//!
//! Ruvo は `node_modules` を読むので、zip にあるパッケージをアプリの `node_modules` に写す。
//! yarn の設定、`.pnp.cjs`、ロックファイルは変えない。

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

/// 写したときの依存の内容を残すファイル。
const STAMP: &str = "node_modules/.ruvo-pnp";

/// アプリか親のフォルダーの `.pnp.cjs`。yarn を使うアプリだけが対象。
fn loader(root: &Path) -> Option<PathBuf> {
	let file = root
		.canonicalize()
		.ok()?
		.ancestors()
		.map(|folder| folder.join(".pnp.cjs"))
		.find(|file| file.is_file())?;

	// 道具の確認は外部のコマンドを使うので、`.pnp.cjs` があるときだけにする。
	(crate::package_manager::select(root) == "yarn").then_some(file)
}

/// 依存が変わると `.pnp.cjs` が変わるので、その内容で見分ける。
fn digest(loader: &Path) -> Result<String> {
	let mut hasher = DefaultHasher::new();

	fs::read(loader)
		.with_context(|| format!("Cannot read {}", loader.display()))?
		.hash(&mut hasher);
	env!("CARGO_PKG_VERSION").hash(&mut hasher);
	Ok(format!("{:016x}", hasher.finish()))
}

/// 依存が前に写した後で変わっていれば、写し直す。PnP でなければ何もしない。
pub fn link(root: &Path) -> Result<()> {
	let Some(loader) = loader(root) else {
		return Ok(());
	};
	let stamp = root.join(STAMP);
	let digest = digest(&loader)?;

	if fs::read_to_string(&stamp).is_ok_and(|saved| saved == digest) {
		return Ok(());
	}

	// 前に写したものは、消した依存が残らないように作り直す。自分で作っていなければ消さない。
	if stamp.is_file() {
		fs::remove_dir_all(root.join("node_modules")).context("Cannot remove node_modules")?;
	}

	eprintln!("Preparing the Yarn PnP packages for Ruvo");

	let status = Command::new("node")
		.arg("-r")
		.arg(&loader)
		.args(["-e", include_str!("pnp.cjs")])
		.arg(".")
		.arg(&digest)
		.current_dir(root)
		// 親の yarn が指定した読み込みは、二重になるので外す。
		.env_remove("NODE_OPTIONS")
		.status()
		.context("Cannot start Node.js")?;

	ensure!(
		status.success(),
		"Cannot prepare the Yarn PnP packages. Run yarn install and try again"
	);
	Ok(())
}
