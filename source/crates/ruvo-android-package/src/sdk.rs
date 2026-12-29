//! Android SDK、NDK、JDK の検出を担当する。
//!
//! 主な機能
//! - 環境変数と標準の場所からの検出
//! - 一番新しい安定版の選択
//! - cargo に渡す環境変数の用意

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs};

use crate::version::{self, Version};
use crate::{Abi, MIN_SDK, PackageError};

/// 必要な build-tools。これより前の zipalign は 16 KB の整列ができない。
const MIN_BUILD_TOOLS: u32 = 35;

/// 必要な platform。Java 側が使う API がそろっている。
const MIN_PLATFORM: u32 = 35;

/// 見つかった開発環境。
#[derive(Debug, Clone)]
pub struct AndroidSdk {
	root: PathBuf,
	platform: (Version, PathBuf),
	build_tools: (Version, PathBuf),
	ndk: PathBuf,
	/// NDK の clang などがある場所。
	toolchain: PathBuf,
	java_home: Option<PathBuf>,
}

impl AndroidSdk {
	/// 環境変数と標準の場所から探す。
	///
	/// SDK は `ANDROID_HOME`、`ANDROID_SDK_ROOT`、標準の場所の順、NDK は `ANDROID_NDK_HOME`、
	/// SDK の中の順、JDK は `JAVA_HOME`、`PATH` の順に使う。
	pub fn find() -> Result<Self, PackageError> {
		let variable = |name| {
			env::var_os(name)
				.filter(|v| !v.is_empty())
				.map(PathBuf::from)
		};
		let root = variable("ANDROID_HOME")
			.or_else(|| variable("ANDROID_SDK_ROOT"))
			.or_else(default_root)
			.filter(|path| path.is_dir())
			.ok_or_else(|| {
				PackageError::missing(
					"Android SDK",
					"Install the SDK with Android Studio, or set ANDROID_HOME to its location.",
				)
			})?;

		Self::open(&root, variable("ANDROID_NDK_HOME"), variable("JAVA_HOME"))
	}

	/// 場所を指定して開く。`ndk` がなければ SDK の中から、`java_home` がなければ `PATH` から探す。
	pub fn open(
		root: &Path,
		ndk: Option<PathBuf>,
		java_home: Option<PathBuf>,
	) -> Result<Self, PackageError> {
		let zipalign = format!("zipalign{EXE_SUFFIX}");
		let build_tools = version::newest(&root.join("build-tools"), "", &zipalign)
			.filter(|(version, _)| version[0] >= MIN_BUILD_TOOLS)
			.ok_or_else(|| {
				install(
					"Android SDK build-tools (35 or later)",
					"build-tools;36.0.0",
				)
			})?;
		let platform = version::newest(&root.join("platforms"), "android-", "android.jar")
			.filter(|(version, _)| version[0] >= MIN_PLATFORM)
			.ok_or_else(|| install("Android SDK platform (35 or later)", "platforms;android-36"))?;
		let ndk = ndk
			.or_else(|| version::newest(&root.join("ndk"), "", "toolchains").map(|(_, path)| path))
			.ok_or_else(|| install("Android NDK", "ndk;28.2.13676358"))?;
		let toolchain =
			toolchain(&ndk).ok_or_else(|| install("Android NDK clang", "ndk;28.2.13676358"))?;

		Ok(Self {
			root: root.to_owned(),
			platform,
			build_tools,
			ndk,
			toolchain,
			java_home,
		})
	}

	/// SDK の場所を返す。
	pub fn root(&self) -> &Path {
		&self.root
	}

	/// NDK の場所を返す。
	pub fn ndk(&self) -> &Path {
		&self.ndk
	}

	/// adb の場所を返す。入っているかは調べない。
	pub fn adb(&self) -> PathBuf {
		self.root
			.join("platform-tools")
			.join(format!("adb{EXE_SUFFIX}"))
	}

	/// エミュレーターの場所を返す。入っているかは調べない。
	pub fn emulator(&self) -> PathBuf {
		self.root
			.join("emulator")
			.join(format!("emulator{EXE_SUFFIX}"))
	}

	/// コンパイル済みの dex を JDK の更新後に作り直すため、Java の版も記録する。
	fn jdk_version(&self) -> String {
		if let Some(home) = &self.java_home
			&& let Ok(release) = fs::read_to_string(home.join("release"))
			&& let Some(version) = release
				.lines()
				.find_map(|line| line.strip_prefix("JAVA_VERSION="))
		{
			return version.trim_matches('"').to_owned();
		}

		std::process::Command::new(self.java_tool("javac"))
			.arg("-version")
			.output()
			.ok()
			.filter(|result| result.status.success())
			.and_then(|result| String::from_utf8(result.stdout).ok())
			.and_then(|text| text.trim().strip_prefix("javac ").map(str::to_owned))
			.unwrap_or_else(|| "unknown".to_owned())
	}

	/// 成果物に影響する道具のバージョンを返す。キャッシュのキーに含める。
	pub fn fingerprint(&self) -> String {
		// NDK は場所ではなく中身で区別する。場所は開発者ごとに違う。
		let ndk = fs::read_to_string(self.ndk.join("source.properties")).unwrap_or_default();
		let revision = ndk
			.lines()
			.find_map(|line| line.strip_prefix("Pkg.Revision")?.split('=').nth(1))
			.unwrap_or("unknown");

		format!(
			"platform={:?} build-tools={:?} ndk={} min-sdk={MIN_SDK} package={} jdk={}",
			self.platform.0,
			self.build_tools.0,
			revision.trim(),
			env!("CARGO_PKG_VERSION"),
			self.jdk_version(),
		)
	}

	/// `cargo build --target` を Android 向けに動かす環境変数を返す。
	///
	/// リンカーのほか、C のソースを含む依存（cc クレート）と bindgen の設定も含む。
	pub fn cargo_env(&self, abi: Abi) -> Vec<(String, OsString)> {
		let target = abi.rust_target();
		let lower = target.replace('-', "_");
		let bin = self.toolchain.join("bin");
		// Windows の NDK では、バージョン付きの clang はバッチファイルになっている。
		let script = if cfg!(windows) { ".cmd" } else { "" };
		let clang = bin.join(format!("{target}{MIN_SDK}-clang{script}"));
		let clangxx = bin.join(format!("{target}{MIN_SDK}-clang++{script}"));
		let sysroot = self.toolchain.join("sysroot");
		// bindgen は空白で区切るので、場所を引用符で囲む。
		let bindgen = format!(
			"--target={target}{MIN_SDK} '--sysroot={}'",
			sysroot.display()
		);

		vec![
			(
				format!("CARGO_TARGET_{}_LINKER", lower.to_uppercase()),
				clang.clone().into(),
			),
			(format!("CC_{lower}"), clang.into()),
			(format!("CXX_{lower}"), clangxx.into()),
			(
				format!("AR_{lower}"),
				bin.join(format!("llvm-ar{EXE_SUFFIX}")).into(),
			),
			(format!("BINDGEN_EXTRA_CLANG_ARGS_{lower}"), bindgen.into()),
		]
	}

	/// コンパイルに使う android.jar の場所を返す。
	pub(crate) fn android_jar(&self) -> PathBuf {
		self.platform.1.join("android.jar")
	}

	/// `JAVA_HOME` で指定された JDK。
	pub(crate) fn java_home(&self) -> Option<&Path> {
		self.java_home.as_deref()
	}

	/// build-tools の中の実行ファイルの場所を返す。
	pub(crate) fn build_tool(&self, name: &str) -> PathBuf {
		self.build_tools.1.join(format!("{name}{EXE_SUFFIX}"))
	}

	/// build-tools の中の jar の場所を返す。
	pub(crate) fn build_jar(&self, name: &str) -> PathBuf {
		self.build_tools.1.join("lib").join(name)
	}

	/// JDK の道具の場所を返す。`JAVA_HOME` がなければ `PATH` に任せる。
	pub fn java_tool(&self, name: &str) -> PathBuf {
		match &self.java_home {
			Some(home) => home.join("bin").join(format!("{name}{EXE_SUFFIX}")),
			None => name.into(),
		}
	}
}

/// sdkmanager で入れる方法を示すエラーを作る。
fn install(what: &'static str, package: &str) -> PackageError {
	PackageError::missing(
		what,
		format!("Install it with the Android Studio SDK Manager or `sdkmanager \"{package}\"`."),
	)
}

/// Android Studio が SDK を入れる標準の場所を返す。
fn default_root() -> Option<PathBuf> {
	if cfg!(windows) {
		return Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Android/Sdk"));
	}

	let folder = if cfg!(target_os = "macos") {
		"Library/Android/sdk"
	} else {
		"Android/Sdk"
	};

	Some(env::home_dir()?.join(folder))
}

/// NDK の中から、このマシンで動く clang のある場所を探す。
///
/// フォルダー名は OS ごとに違い、Apple Silicon でも `darwin-x86_64` になるので、名前を決め打ちしない。
fn toolchain(ndk: &Path) -> Option<PathBuf> {
	fs::read_dir(ndk.join("toolchains/llvm/prebuilt"))
		.ok()?
		.flatten()
		.map(|entry| entry.path())
		.find(|path| path.join("bin").join(format!("clang{EXE_SUFFIX}")).exists())
}
