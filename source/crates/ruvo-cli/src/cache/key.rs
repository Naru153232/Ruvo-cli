//! エンジンをビルドする rustc と、キャッシュキーの計算。ビルドはしない。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use super::{Build, PROFILE};

const ENGINE_CRATE: &str = "ruvo-engine";

/// 対象に組み込む実装だけを選ぶ。未分類の共有クレートは検査対象に含める。
fn uses_crate(name: &str, build: &Build) -> bool {
	match name {
		"ruvo-cli" | "ruvo-compiler" => false,
		"ruvo-android-package" => build.platform == "android",
		"ruvo-storage" => {
			(build.optimize.is_none() || build.features.storage || build.features.files)
				&& matches!(
					build.platform,
					"macos" | "ios" | "android" | "linux" | "windows"
				)
		}
		"ruvo-notifications-apple" => {
			(build.optimize.is_none() || build.features.notifications)
				&& matches!(build.platform, "macos" | "ios")
		}
		"ruvo-location-apple" => {
			(build.optimize.is_none() || build.features.location)
				&& matches!(build.platform, "macos" | "ios")
		}
		"ruvo-native-apple" => {
			(build.optimize.is_none() || build.features.native.any())
				&& matches!(build.platform, "macos" | "ios")
		}
		"ruvo-widgets-apple" => {
			(build.features.widgets && matches!(build.platform, "macos" | "ios"))
				|| (build.optimize.is_none() && build.platform == "ios")
		}
		"ruvo-services-apple" => {
			let used = &build.features;

			(build.optimize.is_none()
				|| used.network
				|| used.websocket
				|| used.secrets
				|| used.biometrics
				|| used.share
				|| used.picker
				|| used.clipboard
				|| used.native.any())
				&& matches!(build.platform, "macos" | "ios")
		}
		"ruvo-websocket" => build.optimize.is_none() || build.features.websocket,
		"ruvo-media-apple" => {
			(build.optimize.is_none() || build.features.audio || build.features.video)
				&& matches!(build.platform, "macos" | "ios")
		}
		"ruvo-host-apple" | "ruvo-render-apple" | "ruvo-js-jsc" => {
			matches!(build.platform, "macos" | "ios")
		}
		"ruvo-js-quickjs" => {
			matches!(build.platform, "headless" | "android" | "linux" | "windows")
		}
		"ruvo-desktop" => matches!(build.platform, "linux" | "windows"),
		"ruvo-svg" => (build.optimize.is_none() || build.features.svg) && build.platform != "web",
		"ruvo-text-parley" | "ruvo-render-cpu" => build.platform != "web",
		"ruvo-dev-client" => build.optimize.is_none() && build.platform != "web",
		host if host.starts_with("ruvo-shell-") => host == build.package,
		_ => true,
	}
}

#[derive(Debug, Clone)]
pub struct Toolchain {
	/// `rustc -Vv` の出力全体。
	pub version: String,
	pub target: String,
}

impl Toolchain {
	/// `source` の rust-toolchain 指定が効くように、その場所で rustc を呼ぶ。
	pub fn detect(source: &Path) -> Result<Self> {
		let out = Command::new("rustc")
			.arg("-Vv")
			.current_dir(source)
			.output()
			.context("Cannot run rustc. Install Rust")?;

		if !out.status.success() {
			bail!("rustc -Vv failed: {}", String::from_utf8_lossy(&out.stderr));
		}

		let version = String::from_utf8(out.stdout)?;
		let target = version
			.lines()
			.find_map(|l| l.strip_prefix("host: "))
			.context("rustc -Vv reported no host")?
			.to_string();

		Ok(Self { version, target })
	}
}

/// 依存ソースやツールチェーンの絶対パスと、配布物に残す固定の名前。
/// ビルドした人のユーザー名が含まれるため置き換える。後の指定が優先される。
pub(super) fn path_prefixes(source: &Path) -> Vec<(PathBuf, &'static str)> {
	let user = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
	let home_of = |variable: &str, default: &str| {
		std::env::var_os(variable)
			.map(PathBuf::from)
			.or_else(|| user.as_ref().map(|home| Path::new(home).join(default)))
	};
	let prefixes = [
		(home_of("CARGO_HOME", ".cargo"), "/cargo"),
		(home_of("RUSTUP_HOME", ".rustup"), "/rustup"),
		(Some(source.to_path_buf()), "/ruvo"),
	];
	let mut found = Vec::new();

	for (path, name) in prefixes {
		let Some(path) = path else {
			continue;
		};
		let real = fs::canonicalize(&path).ok().filter(|real| *real != path);

		found.push((path, name));

		// リンクをたどった場所が記録される場合にも備える。
		found.extend(real.map(|real| (real, name)));
	}

	found
}

/// 依存に含まれる C のコードから、`assert` などが残すパスを除く環境変数。
///
/// cc クレートは値を空白で区切るので、空白を含むパスは指定できず、その場合は残る。
/// MSVC には同じ指定がない。
pub(super) fn c_remaps(
	target: &str,
	prefixes: &[(PathBuf, &'static str)],
) -> Option<(String, String)> {
	if target.ends_with("-msvc") {
		return None;
	}

	let name = format!("CFLAGS_{}", target.replace('-', "_"));
	let mut flags = std::env::var(&name).unwrap_or_default();

	for (path, to) in prefixes {
		if let Some(path) = path
			.to_str()
			.filter(|path| !path.contains(char::is_whitespace))
		{
			flags.push_str(&format!(" -ffile-prefix-map={path}={to}"));
		}
	}

	Some((name, flags.trim_start().to_owned()))
}

/// パスを置き換える rustc の引数。
pub(super) fn remap(from: &Path, to: &str) -> String {
	format!("--remap-path-prefix={}={to}", from.display())
}

/// キャッシュキーを作る。ビルドは一切しない。
pub fn engine_key(source: &Path, toolchain: &Toolchain, build: &Build) -> Result<String> {
	if !source.join("crates").join(ENGINE_CRATE).is_dir() {
		bail!(
			"{} has no crates/{ENGINE_CRATE}. Point --source or RUVO_SOURCE to the Ruvo source",
			source.display()
		);
	}

	let mut files = BTreeMap::new();

	for name in [
		"Cargo.toml",
		"Cargo.lock",
		"rust-toolchain",
		"rust-toolchain.toml",
		".cargo/config.toml",
	] {
		let path = source.join(name);

		if path.is_file() {
			files.insert(name.to_string(), path);
		}
	}

	for entry in fs::read_dir(source.join("crates"))? {
		let entry = entry?;
		let name = entry.file_name().to_string_lossy().into_owned();

		if entry.file_type()?.is_dir() && uses_crate(&name, build) {
			collect(&entry.path(), &format!("crates/{name}"), &mut files)?;
		}
	}

	let mut hash = Sha256::new();
	// 長さを先に書いて、区切りがずれた別の入力が同じハッシュにならないようにする。
	let mut feed = |data: &[u8]| {
		hash.update((data.len() as u64).to_le_bytes());
		hash.update(data);
	};

	feed(toolchain.version.as_bytes());
	feed(build.target.as_bytes());
	feed(build.package.as_bytes());
	feed(PROFILE.as_bytes());

	if let Some(optimize) = build.optimize {
		feed(build.cargo_features().as_bytes());
		feed(optimize.name().as_bytes());
	}

	if let Some(flag) = build.wasm_link_flag() {
		feed(flag.as_bytes());
	}

	if build.remaps_paths() {
		let prefixes = path_prefixes(source);

		for (path, name) in &prefixes {
			feed(remap(path, name).as_bytes());
		}

		if let Some((name, flags)) = c_remaps(&build.target, &prefixes) {
			feed(name.as_bytes());
			feed(flags.as_bytes());
		}
	}

	// 同じ Rust バージョンでも追加のコンパイルフラグで異なる実行ファイルになる。
	let target = build.target.to_ascii_uppercase().replace('-', "_");

	for name in [
		"RUSTFLAGS",
		"CARGO_ENCODED_RUSTFLAGS",
		"MACOSX_DEPLOYMENT_TARGET",
		"IPHONEOS_DEPLOYMENT_TARGET",
		"SDKROOT",
		&format!("CARGO_TARGET_{target}_RUSTFLAGS"),
	] {
		if let Some(value) = std::env::var_os(name) {
			feed(name.as_bytes());
			feed(value.as_encoded_bytes());
		}
	}

	for (name, value) in &build.env {
		feed(name.as_bytes());
		feed(value.as_encoded_bytes());
	}

	for (name, path) in files {
		feed(name.as_bytes());
		feed(&fs::read(&path).with_context(|| format!("Cannot read {}", path.display()))?);
	}

	Ok(hash
		.finalize()
		.iter()
		.take(16)
		.map(|b| format!("{b:02x}"))
		.collect())
}

/// ディレクトリ内のファイルを、ハッシュする順に集める。
fn collect(dir: &Path, prefix: &str, files: &mut BTreeMap<String, PathBuf>) -> Result<()> {
	for entry in fs::read_dir(dir)? {
		let entry = entry?;
		let name = entry.file_name().to_string_lossy().into_owned();
		let kind = entry.file_type()?;
		let crate_root = prefix.matches('/').count() == 1;

		if name == "target"
			|| name.starts_with('.')
			|| name.ends_with('~')
			|| (crate_root
				&& matches!(
					name.as_str(),
					"tests" | "examples" | "benches" | "README.md" | "Cargo.lock"
				)) {
			continue;
		}

		let rel = format!("{prefix}/{name}");

		if kind.is_symlink() {
			bail!("Links in the build source cannot be cached: {rel}");
		}

		if kind.is_dir() {
			collect(&entry.path(), &rel, files)?;
		} else {
			files.insert(rel, entry.path());
		}
	}

	Ok(())
}
