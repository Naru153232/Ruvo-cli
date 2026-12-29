//! このマシンのプロセスとして動かすプラットフォーム。接続先は環境変数で渡す。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

use anyhow::{Context, Result, bail};
use ruvo_compiler::NativeLanguage;
use ruvo_protocol::{DEV_URL_ENV, NATIVE_LIBRARY, TOKEN_ENV};

use super::{App, Driver, LaunchOptions};
use crate::cache::{Build, Toolchain};
use crate::native::{NativeCode, cpp};

/// 実行ファイル1つで動くもの。
pub struct Desktop {
	platform: &'static str,
	package: &'static str,
}

impl Desktop {
	/// パッケージ名は実行ファイル名と同じにする。
	pub fn new(platform: &'static str, package: &'static str) -> Self {
		Self { platform, package }
	}
}

impl Driver for Desktop {
	/// このマシン向けに作る。
	fn build(&self, toolchain: &Toolchain) -> Result<Build> {
		Ok(Build {
			optimize: None,
			features: Default::default(),
			platform: self.platform,
			package: self.package,
			target: toolchain.target.clone(),
			env: Vec::new(),
		})
	}

	/// macOS はアプリとして、それ以外は実行ファイルとして保存する。
	fn collect(&self, source: &Path, release_dir: &Path) -> Result<PathBuf> {
		if self.platform == "macos" {
			return super::apple::bundle(source, release_dir, self.package);
		}

		let name = format!("{}{}", self.package, std::env::consts::EXE_SUFFIX);

		Ok(release_dir.join(name))
	}

	/// 開発接続のないホストと、型検査済みのアプリをまとめる。
	fn package(
		&self,
		source: &Path,
		artifact: &Path,
		staging: &Path,
		app: &crate::package::CompiledApp,
	) -> Result<()> {
		match self.platform {
			"macos" => super::apple::package(source, artifact, staging, app, true, false),
			"linux" | "windows" => package_folder(source, artifact, staging, app),
			_ => bail!("Distribution is not supported for this environment"),
		}
	}

	/// アプリのネイティブコードがあれば、専用の開発用ホストを作る。
	fn develop(
		&self,
		source: &Path,
		artifact: &Path,
		code: &NativeCode,
	) -> Result<Option<PathBuf>> {
		match self.platform {
			"macos" => super::apple_native::develop(source, artifact, code, true),
			_ => develop_folder(self.platform, source, artifact, code),
		}
	}

	/// 子プロセスとして起動する。環境変数は引き継ぐ。
	fn launch(
		&self,
		artifact: &Path,
		url: &str,
		token: &str,
		options: &LaunchOptions,
	) -> Result<Box<dyn App>> {
		let executable = if self.platform == "macos" {
			artifact.join("Contents/MacOS").join(self.package)
		} else {
			artifact.to_path_buf()
		};
		let child = Command::new(executable)
			.env(DEV_URL_ENV, url)
			.env(TOKEN_ENV, token)
			.env(ruvo_protocol::STORAGE_SCOPE_ENV, &options.storage_scope)
			.stdin(Stdio::null())
			.spawn()
			.with_context(|| format!("Cannot start {}", artifact.display()))?;

		Ok(Box::new(Process(child)))
	}
}

/// 実行ファイルと、アプリの C++ から作ったライブラリを同じフォルダーに置く。
fn develop_folder(
	platform: &str,
	source: &Path,
	artifact: &Path,
	code: &NativeCode,
) -> Result<Option<PathBuf>> {
	if !cpp::is_used(code) {
		return Ok(None);
	}

	let name = artifact
		.file_name()
		.context("The host executable has no name")?;
	let folder = code.cached(platform, &[NativeLanguage::Cpp], artifact, |stage| {
		cpp::build(source, code, &stage.join(NATIVE_LIBRARY), false)?;
		crate::cache::copy_artifact(artifact, &stage.join(name))
	})?;

	Ok(Some(folder.join(name)))
}

/// 実行ファイルと、その隣の `resources` にまとめる。ホストはこの場所からアプリを読む。
fn package_folder(
	source: &Path,
	artifact: &Path,
	staging: &Path,
	app: &crate::package::CompiledApp,
) -> Result<()> {
	let resources = staging.join("resources");
	// version は `ruvo/system` の app() が読む。
	let identity = serde_json::json!({
		"name": app.name,
		"identifier": app.identifier,
		"version": app.version,
	});

	fs::create_dir(staging)?;
	let executable = staging.join(format!("Ruvo{}", std::env::consts::EXE_SUFFIX));

	crate::cache::copy_artifact(artifact, &executable)?;

	if let Some(code) = app.code.filter(|code| cpp::is_used(code)) {
		cpp::build(source, code, &staging.join(NATIVE_LIBRARY), !app.debug)?;
	}

	app.write(&resources)?;
	fs::write(
		resources.join("application.json"),
		serde_json::to_vec(&identity)?,
	)?;

	if let Some(icon) = &app.branding.icon {
		if cfg!(windows) {
			super::desktop_icon::windows(&executable, icon)?;
		} else {
			super::desktop_icon::linux(staging, &resources, icon, app.name, app.identifier)?;
		}
	}

	Ok(())
}

/// 起動した子プロセス。
struct Process(Child);

impl App for Process {
	/// 終了を待たずに確認する。
	fn exited(&mut self) -> Result<Option<ExitStatus>> {
		Ok(self.0.try_wait()?)
	}
}

impl Drop for Process {
	/// dev が終わるときにアプリも終わらせる。
	fn drop(&mut self) {
		let _ = self.0.kill();
		let _ = self.0.wait();
	}
}
