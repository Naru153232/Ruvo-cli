//! アプリのソースに書かれた Java と Kotlin を、ホストとは別の dex にする。
//!
//! 主な機能
//! - kotlinc と javac によるコンパイルと、jar を含めた dex への変換
//! - 開発用 APK への追加
//!
//! ホストの classes.dex は共用のまま変えず、classes2.dex から後ろに置く。minSdk が 26 なので、
//! OS が起動時にすべて読む。

use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use crate::apk::find_files;
use crate::{AndroidSdk, MIN_SDK, PackageError, tool};

/// コンパイルするファイル。
#[derive(Debug, Clone, Copy)]
pub struct AppCode<'a> {
	/// 呼び出しの受け口のある `crates/ruvo-shell-android/usercode`。
	pub bridge: &'a Path,
	/// 関数の一覧の Java のソース。
	pub table: &'a str,
	pub java: &'a [PathBuf],
	pub kotlin: &'a [PathBuf],
	/// 一緒に入れるライブラリ。
	pub jars: &'a [PathBuf],
}

/// 見つかった Kotlin のコンパイラ。
struct Kotlin {
	compiler: PathBuf,
	/// アプリに入れる標準ライブラリ。
	library: PathBuf,
}

impl AndroidSdk {
	/// `compile_code` の結果を変える道具の版。キャッシュのキーに含める。
	pub fn code_fingerprint(&self) -> String {
		let kotlin = Kotlin::find().map(|kotlin| {
			let size = fs::metadata(&kotlin.library).map_or(0, |data| data.len());
			let version = kotlin
				.library
				.parent()
				.and_then(Path::parent)
				.and_then(|home| fs::read_to_string(home.join("build.txt")).ok())
				.unwrap_or_default();

			format!("{}|{size}|{}", kotlin.compiler.display(), version.trim())
		});

		format!("{}|{}", self.fingerprint(), kotlin.unwrap_or_default())
	}

	/// コンパイルした dex を、classes2.dex からの名前で `output` に置く。
	pub fn compile_code(&self, code: &AppCode<'_>, output: &Path) -> Result<(), PackageError> {
		let work = tempfile::tempdir_in(output).map_err(PackageError::io(output))?;
		let work = work.path();
		let table = work.join("NativeTable.java");

		fs::write(&table, code.table).map_err(PackageError::io(&table))?;

		let mut java = find_files(code.bridge, "java")?;

		java.push(table);
		java.extend_from_slice(code.java);

		let mut inputs = code.jars.to_vec();

		if !code.kotlin.is_empty() {
			let kotlin = Kotlin::find().ok_or_else(|| {
				PackageError::missing(
					"the Kotlin compiler",
					"Install Android Studio, add kotlinc to PATH, or set KOTLIN_HOME to its location.",
				)
			})?;
			let classes = work.join("kotlin.jar");

			self.compile_kotlin(&kotlin, code.kotlin, &java, &inputs, &classes)?;
			// 依存に標準ライブラリがあれば、同じクラスを二度入れない。
			let has_library = code.jars.iter().any(|jar| {
				jar.file_name()
					.and_then(|name| name.to_str())
					.and_then(|name| name.strip_prefix("kotlin-stdlib-"))
					.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
			});

			if !has_library {
				inputs.push(kotlin.library);
			}
			inputs.push(classes);
		}

		let folder = work.join("classes");
		let classes = work.join("java.jar");

		fs::create_dir(&folder).map_err(PackageError::io(&folder))?;
		tool::run(
			"javac",
			Command::new(self.java_tool("javac"))
				.args([
					"-encoding",
					"UTF-8",
					"--release",
					"11",
					"-Xlint:-options",
					"-parameters",
				])
				.arg("-classpath")
				.arg(self.class_path(&inputs)?)
				.arg("-d")
				.arg(&folder)
				.args(&java),
		)?;
		tool::run(
			"jar",
			Command::new(self.java_tool("jar"))
				.arg("cf0M")
				.arg(&classes)
				.arg("-C")
				.arg(&folder)
				.arg("."),
		)?;
		inputs.push(classes);

		let dex = work.join("dex");

		fs::create_dir(&dex).map_err(PackageError::io(&dex))?;
		tool::run(
			"d8",
			Command::new(self.java_tool("java"))
				.arg("-cp")
				.arg(self.build_jar("d8.jar"))
				.args(["com.android.tools.r8.D8", "--min-api"])
				.arg(MIN_SDK.to_string())
				.arg("--lib")
				.arg(self.android_jar())
				.arg("--output")
				.arg(&dex)
				.args(&inputs),
		)?;

		// d8 は classes.dex、classes2.dex の順に作る。ホストの後ろになるように一つずらす。
		let count = find_files(&dex, "dex")?.len();

		for index in 1..=count {
			let name = if index == 1 {
				"classes.dex".to_owned()
			} else {
				format!("classes{index}.dex")
			};
			let from = dex.join(name);
			let to = output.join(format!("classes{}.dex", index + 1));

			fs::rename(&from, &to).map_err(PackageError::io(&from))?;
		}

		Ok(())
	}

	/// Java のソースも渡し、Kotlin から Java のクラスを使えるようにする。
	fn compile_kotlin(
		&self,
		kotlin: &Kotlin,
		sources: &[PathBuf],
		java: &[PathBuf],
		jars: &[PathBuf],
		output: &Path,
	) -> Result<(), PackageError> {
		let mut command = Command::new(&kotlin.compiler);

		command
			.args([
				"-jvm-target",
				"11",
				"-no-jdk",
				"-no-reflect",
				"-nowarn",
				"-java-parameters",
			])
			.arg("-classpath")
			.arg(self.class_path(jars)?)
			.arg("-d")
			.arg(output)
			.args(sources)
			.args(java);

		if let Some(home) = self.java_home() {
			command.env("JAVA_HOME", home);
		}

		tool::run("kotlinc", &mut command)
	}

	/// android.jar とライブラリを、OS ごとの区切りでつなぐ。
	fn class_path(&self, jars: &[PathBuf]) -> Result<std::ffi::OsString, PackageError> {
		let all = std::iter::once(self.android_jar()).chain(jars.iter().cloned());

		env::join_paths(all).map_err(|error| PackageError::Tool {
			name: "javac".to_owned(),
			output: error.to_string(),
		})
	}

	/// ホストの APK を複製し、アプリの dex を加えて署名し直す。
	pub fn add_code(
		&self,
		apk: &Path,
		code: &AppCode<'_>,
		output: &Path,
	) -> Result<(), PackageError> {
		let parent = output.parent().unwrap_or(Path::new("."));
		let work = tempfile::tempdir_in(parent).map_err(PackageError::io(parent))?;
		let dex = work.path().join("dex");
		let copy = work.path().join("unaligned.apk");

		fs::create_dir(&dex).map_err(PackageError::io(&dex))?;
		self.compile_code(code, &dex)?;
		fs::copy(apk, &copy).map_err(PackageError::io(apk))?;
		self.add_files(&copy, &dex)?;

		let aligned = self.finish(&copy, work.path())?;

		fs::rename(&aligned, output).map_err(PackageError::io(output))
	}
}

impl Kotlin {
	/// `KOTLIN_HOME`、`PATH`、Android Studio の順に探す。自動でダウンロードはしない。
	fn find() -> Option<Self> {
		let script = if cfg!(windows) {
			"kotlinc.bat".to_owned()
		} else {
			format!("kotlinc{EXE_SUFFIX}")
		};
		let mut compilers = Vec::new();

		if let Some(home) = env::var_os("KOTLIN_HOME").filter(|home| !home.is_empty()) {
			compilers.push(PathBuf::from(home).join("bin").join(&script));
		}

		if let Some(path) = env::var_os("PATH") {
			compilers.extend(env::split_paths(&path).map(|folder| folder.join(&script)));
		}

		compilers.extend(
			studios()
				.into_iter()
				.map(|studio| studio.join("plugins/Kotlin/kotlinc/bin").join(&script)),
		);
		compilers.into_iter().find_map(Self::open)
	}

	/// リンクをたどった場所から、標準ライブラリを探す。Homebrew は libexec の中に置く。
	fn open(compiler: PathBuf) -> Option<Self> {
		let real = compiler.canonicalize().ok()?;
		let home = real.parent()?.parent()?;
		let library = ["lib", "libexec/lib"]
			.iter()
			.map(|folder| home.join(folder).join("kotlin-stdlib.jar"))
			.find(|path| path.is_file())?;

		Some(Self { compiler, library })
	}
}

/// Android Studio が入る標準の場所。
fn studios() -> Vec<PathBuf> {
	if cfg!(target_os = "macos") {
		let bundle = "Applications/Android Studio.app/Contents";
		let mut found = vec![Path::new("/").join(bundle)];

		found.extend(env::home_dir().map(|home| home.join(bundle)));
		return found;
	}

	if cfg!(windows) {
		return ["ProgramFiles", "LOCALAPPDATA"]
			.iter()
			.filter_map(env::var_os)
			.flat_map(|folder| {
				let folder = PathBuf::from(folder);

				[
					folder.join("Android/Android Studio"),
					folder.join("Programs/Android Studio"),
				]
			})
			.collect();
	}

	let mut found = vec![
		PathBuf::from("/opt/android-studio"),
		PathBuf::from("/usr/local/android-studio"),
	];

	found.extend(env::home_dir().map(|home| home.join("android-studio")));
	found
}
