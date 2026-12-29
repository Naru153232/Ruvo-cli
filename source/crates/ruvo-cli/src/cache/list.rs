//! 保存したエンジンの一覧を読み出し、必要なときだけ内容を照合する。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use serde::Deserialize;

use super::{PROFILE, fingerprint, guard, integrity};
use crate::platform::Platform;

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub(super) struct Manifest {
	pub(super) artifact: String,
	pub(super) size: u64,
	pub(super) sha256: String,
	pub(super) target: String,
	pub(super) profile: String,
	pub(super) features: Option<String>,
	pub(super) optimize: Option<String>,
}

impl Manifest {
	/// マニフェストの記録と実物を照合する。直接の子以外は対象に含めない。
	pub(super) fn read(dir: &Path, verify: bool) -> Result<Self> {
		let file = dir.join("manifest.json");
		let metadata = file.symlink_metadata()?;

		ensure!(
			metadata.is_file() && metadata.len() <= 8192,
			"The manifest is invalid"
		);
		let item: Self = serde_json::from_slice(&fs::read(file)?)?;

		ensure!(
			!item.target.is_empty()
				&& !item.target.chars().any(char::is_control)
				&& !item.artifact.chars().any(char::is_control)
				&& !item
					.features
					.iter()
					.chain(item.optimize.iter())
					.any(|name| name.chars().any(char::is_control)),
			"The manifest has an invalid name"
		);
		let Some(path) = integrity::child(dir, &item.artifact) else {
			anyhow::bail!("The artifact name is invalid");
		};
		let meta = path.symlink_metadata()?;

		ensure!(
			(meta.is_dir() || meta.is_file()) && item.profile == PROFILE,
			"The artifact is invalid"
		);

		if verify {
			let (size, digest) = fingerprint(&path)?;

			ensure!(
				size == item.size && digest == item.sha256,
				"The artifact contents changed"
			);
		}

		Ok(item)
	}
}

/// 扱うのは既知のホストだけ。Cargo の中間ファイルや一時出力と区別する。
pub(super) const PLATFORMS: [&str; 7] = [
	"android", "headless", "ios", "linux", "macos", "web", "windows",
];

/// 保存場所から確定した名前を使う。マニフェストの中のパスを削除先にしない。
#[derive(Debug)]
pub(super) struct Folder {
	pub(super) platform: &'static str,
	pub(super) key: String,
	pub(super) path: PathBuf,
}

/// 既知のプラットフォームの直下にあるキー形式の通常ディレクトリを列挙する。
pub(super) fn folders(base: &Path, only: Option<Platform>) -> Result<Vec<Folder>> {
	let mut result = Vec::new();

	if !guard::directory(base)? {
		return Ok(result);
	}

	for platform in PLATFORMS {
		let dir = base.join(platform);

		if only.is_some_and(|p| p.name() != platform) || !guard::directory(&dir)? {
			continue;
		}

		for entry in fs::read_dir(dir)? {
			let entry = entry?;
			let Some(key) = entry.file_name().to_str().map(str::to_owned) else {
				continue;
			};

			if key.len() == 32 && key.bytes().all(|c| c.is_ascii_hexdigit()) {
				ensure!(
					entry.file_type()?.is_dir(),
					"Invalid cache location {platform} {key}"
				);
				result.push(Folder {
					platform,
					key,
					path: entry.path(),
				});
			}
		}
	}

	result.sort_by(|a, b| (a.platform, &a.key).cmp(&(b.platform, &b.key)));
	Ok(result)
}

/// 既存の一覧と JSON の形式を保ち、容量の合計が表現できない場合は失敗とする。
pub fn list(home: &Path, only: Option<Platform>, verify: bool, json: bool) -> Result<()> {
	let base = home.join("engines");
	let mut entries = Vec::new();
	let mut bytes = 0u64;
	let mut failures = 0;

	for Folder {
		platform,
		key,
		path,
	} in folders(&base, only)?
	{
		let entry = match Manifest::read(&path, verify) {
			Ok(item) => {
				bytes = bytes
					.checked_add(item.size)
					.ok_or_else(|| anyhow::anyhow!("Total size exceeds the limit"))?;

				if !json {
					println!(
						"{platform:<9} {key}  {:>10}  {}  {}",
						item.size, item.artifact, item.target
					);
				}

				serde_json::json!({ "platform": platform, "key": key, "bytes": item.size,
					"target": item.target, "artifact": item.artifact })
			}
			Err(error) => {
				failures += 1;

				if !json {
					eprintln!("{platform} {key}  {error}");
				}

				serde_json::json!({ "platform": platform, "key": key, "error": error.to_string() })
			}
		};

		entries.push(entry);
	}

	if json {
		println!(
			"{}",
			serde_json::json!({ "path": base, "bytes": bytes, "entries": entries, "errors": failures })
		);
	} else {
		println!(
			"{} • {} entries, {bytes} bytes total, {failures} broken",
			base.display(),
			entries.len()
		);
	}

	ensure!(
		failures == 0,
		"The cache is corrupted. Run setup or build again for that target"
	);
	Ok(())
}
