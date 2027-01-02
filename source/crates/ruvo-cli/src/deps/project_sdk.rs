//! 開発中はクローンの SDK をアプリに反映する。公開版に戻したときも同じ版番号だけで判定しない。

use super::{CORE, VERSION, is_clone, managed, manifest, number, provide_at};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

/// CLI の自動同期を止める指定。ユーザーがリンクした SDK や任意の別パッケージは対象にしない。
pub(super) fn enabled() -> bool {
	!["RUVO_NO_INSTALL", "RUVO_NO_UPDATE", "CI"]
		.iter()
		.any(|key| std::env::var_os(key).is_some())
}

/// 公式の npm 依存だけを扱う。file:、workspace:、別名の指定や先行版は残す。
pub(super) fn official(name: &str, spec: &str) -> bool {
	let version = if name == "ruvo" {
		if spec == "npm:@ruvodev/core" {
			return true;
		}
		let Some(version) = spec.strip_prefix("npm:@ruvodev/core@") else {
			return false;
		};
		version
	} else if name == CORE {
		spec
	} else {
		return false;
	};
	let numeric = ["<=", "~", "^", "="]
		.iter()
		.find_map(|op| version.strip_prefix(op))
		.unwrap_or(version);

	matches!(version, "latest" | "*")
		|| (numeric.split('.').count() == 3
			&& numeric.bytes().all(|c| c.is_ascii_digit() || c == b'.')
			&& number(numeric)
				.zip(number(VERSION))
				.is_some_and(|(asked, cli)| asked <= cli))
}

/// レジストリの依存と、その置き場所。別名と直接参照、開発用の区別を変えない。
pub(super) struct Dependency<'a> {
	pub name: &'static str,
	pub spec: &'a str,
	pub dev: bool,
}

/// アプリが直接指定した SDK を探す。重複した指定や手動の上書きには介入しない。
pub(super) fn dependencies(package: &Value) -> impl Iterator<Item = Dependency<'_>> {
	["ruvo", CORE].into_iter().filter_map(|name| {
		let (spec, dev) = match (
			package["dependencies"][name].as_str(),
			package["devDependencies"][name].as_str(),
		) {
			(Some(spec), None) => (spec, false),
			(None, Some(spec)) => (spec, true),
			_ => return None,
		};
		if !official(name, spec)
			|| [name, CORE].iter().any(|key| {
				package["overrides"].get(*key).is_some()
					|| package["resolutions"].get(*key).is_some()
					|| package["pnpm"]["overrides"].get(*key).is_some()
			}) {
			return None;
		}
		Some(Dependency { name, spec, dev })
	})
}

/// 本体に結び付いたリンクや手元のパッケージ、新しい版は変更しない。
pub(super) fn writable(root: &Path, name: &str) -> bool {
	let modules = root.join("node_modules");
	let target = modules.join(name);
	if (name == CORE && modules.join("@ruvodev").is_symlink())
		|| [
			&modules,
			&target,
			&target.join("src"),
			&target.join("package.json"),
		]
		.iter()
		.any(|path| path.is_symlink())
	{
		return false;
	}
	if !target.exists() {
		return true;
	}
	manifest(&target).is_some_and(|current| {
		current["name"]
			.as_str()
			.is_none_or(|n| n == CORE || n == "ruvo")
			&& current["version"]
				.as_str()
				.and_then(number)
				.zip(number(VERSION))
				.is_some_and(|(have, cli)| have <= cli)
	})
}

/// 管理印がある場合も、アプリがローカル依存に切り替えた後は更新しない。
pub(super) fn manages_alias(package: &Value) -> bool {
	managed(package) && dependencies(package).any(|dep| dep.name == "ruvo" && !dep.dev)
}

/// 同じ版でも手元の変更を反映する。通常の npm 依存やロックは開発版のローカルパスに書き換えない。
pub(super) fn sync(root: &Path, source: &Path, package: &Value) -> Result<()> {
	if !enabled() || package.get("ruvoSdk").is_some() && !managed(package) {
		return Ok(());
	}
	if !is_clone(source) {
		return restore_published(root, source, package);
	}
	for dep in dependencies(package) {
		if dep.name == "ruvo" && !dep.dev && managed(package) {
			// 従来から CLI が管理する別名は install_missing でロックも合わせる。
			continue;
		}
		if writable(root, dep.name) {
			provide_at(root, source, dep.name)?;
		}
	}
	Ok(())
}

/// 版番号だけでは npm が区別できない、開発版の写しを公開版の中身に戻す。
pub(super) fn restore_published(root: &Path, source: &Path, package: &Value) -> Result<()> {
	for dep in dependencies(package) {
		// 開発版から同じ番号の公開版へ戻す。番号の古いものは更新時にロックごと合わせる。
		let installed = manifest(&root.join("node_modules").join(dep.name));
		if installed.is_some_and(|p| p["ruvoDevelopment"].is_string() && p["version"] == VERSION)
			&& writable(root, dep.name)
		{
			let published;
			let path = if source.as_os_str().is_empty() {
				published = super::sdk_source()?;
				published.as_path()
			} else {
				source
			};
			provide_at(root, path, dep.name)?;
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	use serde_json::json;
	use std::fs;

	/// 同じ npm 版でも開発中の変更を反映し、公開版に戻せる。アプリのロックや他の依存はそのまま。
	#[test]
	fn same_version_development_edits_and_return_to_release() -> Result<()> {
		let temp = tempfile::tempdir()?;
		let source = temp.path().join("source");
		let app = temp.path().join("app");
		let sdk = source.join("packages/ruvo");
		let installed = app.join("node_modules/ruvo");
		fs::create_dir_all(sdk.join("src"))?;
		fs::create_dir_all(installed.join("src"))?;
		fs::create_dir(source.join(".git"))?;
		fs::write(
			sdk.join("package.json"),
			json!({"name":"ruvo","version":VERSION,"scripts":{},"devDependencies":{},"bin":{}})
				.to_string(),
		)?;
		fs::write(sdk.join("src/index.ts"), "one")?;
		fs::write(installed.join("src/deleted.ts"), "unused")?;
		assert!(provide_at(&app, &source, "ruvo")?);
		assert!(!installed.join("src/deleted.ts").exists());
		let first = manifest(&installed).unwrap();
		assert_eq!(first["name"], CORE);
		assert!(first["ruvoDevelopment"].is_string() && first.get("bin").is_none());
		let file = installed.join("src/index.ts");
		let stamp = fs::metadata(&file)?.modified()?;
		assert!(provide_at(&app, &source, "ruvo")?);
		assert_eq!(stamp, fs::metadata(&file)?.modified()?);
		fs::write(sdk.join("src/index.ts"), "two")?;
		assert!(provide_at(&app, &source, "ruvo")?);
		assert_eq!(fs::read_to_string(&file)?, "two");
		fs::remove_dir(source.join(".git"))?;
		fs::write(sdk.join("src/index.ts"), "release")?;
		assert!(provide_at(&app, &source, "ruvo")?);
		assert_eq!(fs::read_to_string(file)?, "release");
		assert!(
			manifest(&installed)
				.unwrap()
				.get("ruvoDevelopment")
				.is_none()
		);
		Ok(())
	}

	/// アプリ側のリンクを通して外部やストアと共有したファイルを書き換えない。
	#[test]
	#[cfg(unix)]
	fn leaves_linked_files_untouched() -> Result<()> {
		use std::os::unix::fs::symlink;
		let dir = tempfile::tempdir()?;
		let root = dir.path();
		let sdk = root.join("packages/ruvo");
		let target = root.join("node_modules/ruvo");
		fs::create_dir_all(sdk.join("src"))?;
		fs::create_dir_all(target.join("src"))?;
		fs::write(
			sdk.join("package.json"),
			json!({"version":VERSION}).to_string(),
		)?;
		fs::write(sdk.join("src/new.ts"), "new")?;
		fs::write(sdk.join("src/stored.ts"), "new")?;
		let external = root.join("outside");
		fs::write(&external, "old")?;
		symlink(&external, target.join("src/new.ts"))?;
		fs::hard_link(&external, target.join("src/stored.ts"))?;
		provide_at(root, root, "ruvo")?;
		assert_eq!(fs::read_to_string(&external)?, "old");
		assert!(target.join("src/new.ts").is_symlink());
		assert_eq!(fs::read_to_string(target.join("src/stored.ts"))?, "new");
		Ok(())
	}

	/// 古い通常依存と管理対象を識別し、ローカル指定・先行版・新しい版を対象外にする。
	#[test]
	fn registry_dependencies_only() {
		for spec in [
			"file:../lib",
			"workspace:*",
			"npm:another@1.0.0",
			"npm:@ruvodev/core@999.0.0",
			"npm:@ruvodev/core@beta",
			"npm:@ruvodev/core@>0.0.1",
			"npm:@ruvodev/core@0.0.1.1",
			"npm:@ruvodev/core@^~0.0.1",
			"npm:@ruvodev/core@1.0.0-rc",
		] {
			assert!(!official("ruvo", spec), "{spec}");
			assert!(!manages_alias(
				&json!({"ruvoSdk":"cli","dependencies":{"ruvo":spec}})
			));
		}
		assert!(official("ruvo", "npm:@ruvodev/core@0.0.1"));
		assert!(official(CORE, "^0.0.1"));
	}
}
