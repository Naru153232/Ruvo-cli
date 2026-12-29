//! Ruvo が利用する保存先を集計する。リンクをたどらず、ファイルの中身は読まない。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;

use super::guard;

/// 中間生成物は複数の OS が共有するため、対象別に重複計上しない。
const AREAS: [&str; 6] = [
	"engines",
	"build",
	"build-debug",
	"build-balanced",
	"build-size",
	"build-speed",
];

#[derive(Serialize)]
pub(super) struct Area {
	pub(super) name: &'static str,
	pub(super) bytes: u64,
	pub(super) files: u64,
	pub(super) skipped: u64,
}

/// ファイル長の合計を求める。同じ実体のハードリンクも名前ごとに一度数える。
pub(super) fn measure(home: &Path, name: &'static str) -> Result<Area> {
	let mut area = Area {
		name,
		bytes: 0,
		files: 0,
		skipped: 0,
	};
	let root = home.join(name);

	if !guard::directory(&root)? {
		return Ok(area);
	}

	let mut dirs = vec![root];

	while let Some(dir) = dirs.pop() {
		for item in fs::read_dir(&dir).with_context(|| format!("Cannot read {}", dir.display()))? {
			let entry = item?;

			#[cfg(not(unix))]
			if name == "engines" && entry.file_name() == ".ruvo-cache-lock" {
				continue;
			}

			let meta = entry.metadata()?;

			if meta.is_dir() {
				dirs.push(entry.path());
			} else if meta.is_file() {
				area.bytes = area
					.bytes
					.checked_add(meta.len())
					.context("Size exceeds the limit")?;
				area.files += 1;
			} else {
				area.skipped += 1;
			}
		}
	}

	Ok(area)
}

/// 人が読み取るときはバイト単位の大きさに応じて二進接頭辞を使う。
pub(super) fn display(bytes: u64) -> String {
	let unit = if bytes >= 1 << 30 {
		("GiB", 1 << 30)
	} else if bytes >= 1 << 20 {
		("MiB", 1 << 20)
	} else if bytes >= 1 << 10 {
		("KiB", 1 << 10)
	} else {
		return format!("{bytes} B");
	};

	format!("{:.2} {}", bytes as f64 / f64::from(unit.1), unit.0)
}

/// 記録上のホスト容量と区別できるよう、マニフェストや中間生成物も含めて表示する。
pub(super) fn show(home: &Path, json: bool) -> Result<()> {
	let mut areas = Vec::new();
	let mut bytes = 0u64;

	for name in AREAS {
		let area =
			measure(home, name).with_context(|| format!("Cannot measure the size of {name}"))?;

		bytes = bytes
			.checked_add(area.bytes)
			.context("Total size exceeds the limit")?;

		if !json {
			println!(
				"{name:<15} {:>12}  ({:>12} B) • {} files, {} excluded",
				display(area.bytes),
				area.bytes,
				area.files,
				area.skipped
			);
		}

		areas.push(area);
	}

	if json {
		println!(
			"{}",
			serde_json::json!({ "path": home, "bytes": bytes, "areas": areas })
		);
	} else {
		println!(
			"{} • total file length {} ({bytes} B)",
			home.display(),
			display(bytes)
		);
		println!(
			"Only old hosts under engines can be cleaned up. Use ruvo cache --prune to see candidates."
		);
	}

	Ok(())
}
