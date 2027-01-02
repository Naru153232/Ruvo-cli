//! アプリが指定したデータだけを、署名前に iOS の本体へ同梱する。

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, ensure};

#[derive(Default)]
pub(crate) struct Resources {
	entries: Vec<(PathBuf, PathBuf)>,
}

impl Resources {
	/// プロジェクト外の参照、同名の出力、署名に関わる項目を先に検出する。
	pub(crate) fn resolve(root: &Path, paths: &[String]) -> Result<Self> {
		let mut result = Self::default();
		let mut names = BTreeSet::new();

		for path in paths {
			let mut source = root.to_path_buf();
			for part in Path::new(path).components() {
				if part == Component::CurDir {
					continue;
				}
				ensure!(
					matches!(part, Component::Normal(_)),
					"ios.resources needs a project-relative path: {path}"
				);
				source.push(part);
				let meta = source
					.symlink_metadata()
					.with_context(|| format!("Cannot read ios.resources entry {path}"))?;
				ensure!(
					!meta.is_symlink(),
					"ios.resources cannot follow symlinks: {path}"
				);
			}
			ensure!(source != root, "Missing ios.resources file name");
			let name = source
				.file_name()
				.and_then(|s| s.to_str())
				.context("Invalid resource name")?;
			let key = name.to_lowercase();
			ensure!(
				!name.starts_with('.')
					&& !matches!(
						key.as_str(),
						"info.plist"
							| "privacyinfo.xcprivacy"
							| "assets.car"
							| "ruvo-shell-ios"
							| "embedded.mobileprovision"
							| "_codesignature"
							| "plugins"
							| "frameworks"
							| "pkginfo"
					)
					&& names.insert(key.clone()),
				"Reserved or duplicate resource name: {name}"
			);
			ensure!(
				!source.is_dir() || key.ends_with(".bundle"),
				"Only .bundle directories and data files are supported: {path}"
			);
			result.collect(&source, Path::new(name))?;
		}
		Ok(result)
	}

	/// バンドル内のディレクトリも展開し、リンクや実行コードは同梱しない。
	fn collect(&mut self, source: &Path, relative: &Path) -> Result<()> {
		let meta = source.symlink_metadata()?;
		let ext = source
			.extension()
			.and_then(|s| s.to_str())
			.unwrap_or_default()
			.to_ascii_lowercase();
		ensure!(
			(meta.is_file() || meta.is_dir())
				&& !matches!(
					ext.as_str(),
					"framework"
						| "appex"
						| "app"
						| "dylib"
						| "a"
						| "mobileprovision"
						| "p12"
						| "p8"
						| "entitlements"
				),
			"Unsupported resource: {}",
			source.display()
		);
		self.entries.push((source.to_owned(), relative.to_owned()));
		if meta.is_dir() {
			for entry in fs::read_dir(source)? {
				let entry = entry?;
				self.collect(&entry.path(), &relative.join(entry.file_name()))?;
			}
		}
		Ok(())
	}

	/// 既存のファイルとは結合せず、データに実行権限を付けない。
	pub(crate) fn install(&self, app: &Path) -> Result<()> {
		for (source, relative) in &self.entries {
			let dest = app.join(relative);
			let meta = source.symlink_metadata()?;
			if meta.is_dir() {
				fs::create_dir(&dest)
					.with_context(|| format!("Cannot add {}", relative.display()))?;
			} else {
				ensure!(meta.is_file(), "Invalid resource: {}", source.display());
				let mut output = fs::File::create_new(&dest)
					.with_context(|| format!("Cannot add {}", relative.display()))?;
				io::copy(&mut fs::File::open(source)?, &mut output)?;
			}
		}
		Ok(())
	}
}
