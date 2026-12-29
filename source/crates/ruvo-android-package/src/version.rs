//! SDK のフォルダー名に含まれるバージョンの比較を担当する。

use std::fs;
use std::path::{Path, PathBuf};

/// 数字を `.` でつないだバージョン。`37.0` と `37` のような書き方の違いを許す。
pub type Version = Vec<u32>;

/// バージョンを読む。`rc1` や `ext18` の付いた試験版と拡張版は `None`。
pub fn parse(text: &str) -> Option<Version> {
	text.split('.').map(|part| part.parse().ok()).collect()
}

/// `parent` の中から、名前が `prefix` + バージョンの一番新しいフォルダーを選ぶ。
/// `required` がないものは、途中までしか入っていないとみなして除く。
pub fn newest(parent: &Path, prefix: &str, required: &str) -> Option<(Version, PathBuf)> {
	fs::read_dir(parent)
		.ok()?
		.flatten()
		.filter_map(|entry| {
			let name = entry.file_name();
			let version = parse(name.to_str()?.strip_prefix(prefix)?)?;
			let path = entry.path();

			path.join(required).exists().then_some((version, path))
		})
		.max()
}
