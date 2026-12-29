//! ruvo.json の `dependencies` に書いた、アプリだけが使う外部ライブラリを取得する。
//!
//! 主な機能
//! - Android は Gradle で Maven のライブラリを解決し、jar と aar の中の jar を集める
//! - Windows は nuget で取得し、C++ のヘッダーと静的ライブラリの場所を集める
//! - 一覧が同じ間は `.ruvo/native` の取得結果を使い回す
//!
//! 指定のないアプリでは何も実行せず、道具も要らない。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf, absolute};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

/// 取得が終わったことを示すファイル。
const DONE: &str = "done";

/// 一覧ごとの取得先。途中で失敗した内容は残さない。
fn folder(root: &Path, kind: &str, list: &str) -> Result<PathBuf> {
	let key: String = Sha256::digest(list.as_bytes())
		.iter()
		.take(8)
		.map(|byte| format!("{byte:02x}"))
		.collect();

	Ok(absolute(root)?.join(".ruvo/native").join(kind).join(key))
}

/// 前の失敗の残りを消して、空のフォルダーを作る。
fn prepare(folder: &Path) -> Result<()> {
	if folder.exists() {
		fs::remove_dir_all(folder)?;
	}

	fs::create_dir_all(folder)?;
	Ok(())
}

/// 道具を実行し、失敗ならその出力を見せる。
fn run(command: &mut Command, name: &str, help: &str) -> Result<()> {
	let output = command
		.output()
		.with_context(|| format!("Cannot run {name}. {help}"))?;

	ensure!(
		output.status.success(),
		"{name} failed.\n{}{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	Ok(())
}

/// フォルダーの中の、指定した拡張子のファイル。名前の順。
fn files(folder: &Path, extension: &str) -> Result<Vec<PathBuf>> {
	let mut found = Vec::new();

	if !folder.is_dir() {
		return Ok(found);
	}

	for entry in fs::read_dir(folder)? {
		let path = entry?.path();

		if path.extension().is_some_and(|value| value == extension) {
			found.push(path);
		}
	}

	found.sort();
	Ok(found)
}

/// 解決の条件。Android 版があれば選び、なければ普通の Java のライブラリを使う。
const GRADLE_HEAD: &str = r#"plugins { id 'java-base' }

def platform = Attribute.of('org.jetbrains.kotlin.platform.type', String)

class Compatible implements AttributeCompatibilityRule<String> {
	void execute(CompatibilityCheckDetails<String> details) {
		if (details.producerValue == 'jvm') {
			details.compatible()
		}
	}
}

class Preferred implements AttributeDisambiguationRule<String> {
	void execute(MultipleCandidatesDetails<String> details) {
		if (details.candidateValues.contains('androidJvm')) {
			details.closestMatch('androidJvm')
		}
	}
}

repositories {
	mavenCentral()
	google()
}
configurations {
	ruvo {
		canBeConsumed = false
		attributes {
			attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, Usage.JAVA_RUNTIME))
			attribute(Category.CATEGORY_ATTRIBUTE, objects.named(Category, Category.LIBRARY))
			attribute(TargetJvmEnvironment.TARGET_JVM_ENVIRONMENT_ATTRIBUTE,
				objects.named(TargetJvmEnvironment, TargetJvmEnvironment.ANDROID))
			attribute(platform, 'androidJvm')
		}
	}
}
dependencies.attributesSchema.attribute(platform) {
	compatibilityRules.add(Compatible)
	disambiguationRules.add(Preferred)
}
"#;

/// Gradle に解決だけをさせる設定。
fn gradle_script(list: &[String]) -> String {
	let lines: String = list
		.iter()
		.map(|name| format!("\truvo '{name}'\n"))
		.collect();

	format!(
		"{GRADLE_HEAD}dependencies {{\n{lines}}}\n\
		 tasks.register('ruvoCopy', Copy) {{\n\tfrom configurations.ruvo\n\tinto 'libs'\n}}\n"
	)
}

/// aar から jar を取り出す。`jar` は JDK の道具。
fn unpack(aar: &Path, libs: &Path, jar: &Path) -> Result<()> {
	let name = aar
		.file_stem()
		.context("The aar has no name")?
		.to_string_lossy()
		.into_owned();
	let out = libs.join(format!("{name}.unpacked"));

	fs::create_dir_all(&out)?;
	run(
		Command::new(jar).arg("xf").arg(aar).current_dir(&out),
		"jar",
		"Install a JDK",
	)?;

	// リソースと .so は APK の組み立てが違うので、黙って欠けたアプリを作らない。
	for part in ["res", "jni"] {
		ensure!(
			!out.join(part).is_dir(),
			"{name} has resources or native libraries ({part}), so it cannot be used yet"
		);
	}

	let classes = out.join("classes.jar");

	if classes.is_file() {
		fs::rename(classes, libs.join(format!("{name}.jar")))?;
	}

	for (index, path) in files(&out.join("libs"), "jar")?.into_iter().enumerate() {
		fs::rename(path, libs.join(format!("{name}-{index}.jar")))?;
	}

	Ok(())
}

/// Android のライブラリを取得し、組み込む jar を返す。
pub fn android(root: &Path, list: &[String], jar: &Path) -> Result<Vec<PathBuf>> {
	if list.is_empty() {
		return Ok(Vec::new());
	}

	let work = folder(root, "android-libs", &list.join("\n"))?;
	let libs = work.join("libs");

	if !work.join(DONE).is_file() {
		prepare(&work)?;
		fs::write(work.join("build.gradle"), gradle_script(list))?;
		fs::write(work.join("settings.gradle"), "rootProject.name = 'ruvo'\n")?;

		let gradle = if cfg!(windows) {
			"gradle.bat"
		} else {
			"gradle"
		};

		run(
			Command::new(gradle)
				.args(["--quiet", "ruvoCopy"])
				.current_dir(&work),
			"gradle",
			"dependencies.android in ruvo.json needs Gradle. Add it to PATH",
		)?;

		for aar in files(&libs, "aar")? {
			unpack(&aar, &libs, jar)?;
		}

		fs::write(work.join(DONE), "")?;
	}

	files(&libs, "jar")
}

/// C++ のコンパイルに足す場所。
#[derive(Debug, Default)]
pub struct CppLibraries {
	pub includes: Vec<PathBuf>,
	pub libraries: Vec<PathBuf>,
}

/// nuget が展開した一つのパッケージから、ヘッダーと静的ライブラリを集める。
fn collect(package: &Path, arch: &str, found: &mut CppLibraries) -> Result<()> {
	let native = package.join("build/native");

	for include in [native.join("include"), package.join("include")] {
		if include.is_dir() {
			found.includes.push(include);
		}
	}

	for libraries in [
		native.join("lib").join(arch),
		native.join(arch),
		package.join("lib/native").join(arch),
	] {
		found.libraries.extend(files(&libraries, "lib")?);
	}

	// dll はアプリの隣に置く仕組みがまだないので、起動しないアプリを作らない。
	let dlls = package.join(format!("runtimes/win-{arch}/native"));

	ensure!(
		files(&dlls, "dll")?.is_empty(),
		"{} contains a dll, so it cannot be used yet. Use a static library or header-only package",
		package.display()
	);
	Ok(())
}

/// Windows のライブラリを取得する。版は利用者が書いたものをそのまま使う。
pub fn windows(root: &Path, list: &BTreeMap<String, String>, arch: &str) -> Result<CppLibraries> {
	let mut found = CppLibraries::default();

	if list.is_empty() {
		return Ok(found);
	}

	let arch = match arch {
		"x86_64" => "x64",
		"aarch64" => "arm64",
		other => bail!("dependencies.windows does not support {other}"),
	};
	let text: String = list
		.iter()
		.map(|(name, version)| format!("{name} {version}\n"))
		.collect();
	let work = folder(root, "nuget", &text)?;

	if !work.join(DONE).is_file() {
		prepare(&work)?;

		for (name, version) in list {
			run(
				Command::new("nuget")
					.args(["install", name, "-Version", version, "-NonInteractive"])
					.arg("-OutputDirectory")
					.arg(&work),
				"nuget",
				"dependencies.windows in ruvo.json needs nuget.exe. Add it to PATH",
			)?;
		}

		fs::write(work.join(DONE), "")?;
	}

	let mut packages: Vec<PathBuf> = fs::read_dir(&work)?
		.map(|entry| entry.map(|entry| entry.path()))
		.collect::<std::io::Result<_>>()?;

	packages.sort();

	for package in packages.iter().filter(|path| path.is_dir()) {
		collect(package, arch, &mut found)?;
	}

	Ok(found)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Gradle と jar が要るので、指定したときだけ実際の取得を確かめる。
	#[test]
	#[ignore = "Gradle とネットワークが必要"]
	fn downloads_android_library() {
		let root = tempfile::tempdir().unwrap();
		let list = vec!["com.squareup.okhttp3:okhttp:4.12.0".to_owned()];
		let jars = android(root.path(), &list, Path::new("jar")).unwrap();

		assert!(jars.iter().any(|path| {
			path.file_name()
				.is_some_and(|name| name.to_string_lossy().starts_with("okio"))
		}));
	}

	/// 指定がなければ、道具を実行しない。
	#[test]
	fn does_nothing_without_list() {
		let root = Path::new("/nonexistent");

		assert!(android(root, &[], Path::new("jar")).unwrap().is_empty());
		assert!(
			windows(root, &BTreeMap::new(), "x86_64")
				.unwrap()
				.includes
				.is_empty()
		);
	}
}
