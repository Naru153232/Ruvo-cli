//! ボタンが使う App Intent の一覧 (`Metadata.appintents`) を作る。
//!
//! OS は、この一覧にある Intent だけを実行する。Xcode を使わないので、`swiftc` に定数の値を
//! 書き出させて、Xcode に入っている `appintentsmetadataprocessor` に渡す。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

/// OS が読むフォルダーの名前。
pub(super) const METADATA: &str = "Metadata.appintents";
/// 定数の値を集めるプロトコル。
const PROTOCOLS: &str = r#"["AppIntent","LiveActivityIntent","AppEntity","AppEnum","EntityQuery","AppShortcutsProvider","AppIntentsPackage","DynamicOptionsProvider"]"#;

/// 変換の結果と、一覧の置き場所。
pub(super) struct Build<'a> {
	pub work: &'a Path,
	pub sdk: &'a str,
	pub triple: &'a str,
	pub module: &'a str,
	pub sources: &'a [PathBuf],
	pub binary: &'a Path,
	pub output: &'a Path,
}

/// `swiftc` に足す指定。定数の値の書き出しは、モジュール全体をまとめて変換するときだけ使える。
pub(super) fn options(work: &Path) -> Result<Vec<std::ffi::OsString>> {
	let protocols = work.join("protocols.json");

	fs::write(&protocols, PROTOCOLS)?;

	Ok(vec![
		"-whole-module-optimization".into(),
		"-emit-const-values-path".into(),
		work.join("intents.swiftconstvalues").into(),
		"-Xfrontend".into(),
		"-const-gather-protocols-file".into(),
		"-Xfrontend".into(),
		protocols.into(),
	])
}

/// 一覧を作る。失敗してもアプリは作り、ボタンが反応しないことを知らせる。
pub(super) fn extract(build: &Build) {
	if let Err(error) = run(build) {
		eprintln!(
			"Warning: could not create App Intents metadata. \
			 Live Activity and widget buttons will not respond.\n{error:#}"
		);
	}
}

fn run(build: &Build) -> Result<()> {
	let list = |name: &str, paths: &[PathBuf]| -> Result<PathBuf> {
		let file = build.work.join(name);
		let text: String = paths
			.iter()
			.map(|path| format!("{}\n", path.display()))
			.collect();

		fs::write(&file, text)?;
		Ok(file)
	};
	let sources = list("sources.txt", build.sources)?;
	let values = list("values.txt", &[build.work.join("intents.swiftconstvalues")])?;
	let sdk_root = output(Command::new("xcrun").args(["--sdk", build.sdk, "--show-sdk-path"]))?;
	// `.../XcodeDefault.xctoolchain/usr/bin/swiftc` の 3 つ上がツール一式。
	let compiler = PathBuf::from(output(Command::new("xcrun").args(["--find", "swiftc"]))?);
	let toolchain = compiler
		.ancestors()
		.nth(3)
		.context("Cannot locate the Swift toolchain")?;
	let version = output(Command::new("xcodebuild").arg("-version"))?;
	let version = version
		.split_whitespace()
		.last()
		.context("Cannot read the Xcode version")?;
	let deployment = build
		.triple
		.split("-ios")
		.nth(1)
		.and_then(|rest| rest.split('-').next())
		.context("Not an iOS target")?;
	let mut command = Command::new("xcrun");

	command
		.arg("appintentsmetadataprocessor")
		.arg("--output")
		.arg(build.output)
		.arg("--toolchain-dir")
		.arg(toolchain)
		.args(["--module-name", build.module])
		.args(["--sdk-root", &sdk_root])
		.args(["--xcode-version", version])
		.args(["--platform-family", "iOS"])
		.args(["--deployment-target", deployment])
		.args(["--target-triple", build.triple])
		.arg("--source-file-list")
		.arg(sources)
		.arg("--swift-const-vals-list")
		.arg(values)
		.arg("--binary-file")
		.arg(build.binary)
		.args(["--compile-time-extraction", "--force"]);
	output(&mut command)?;
	ensure!(
		build.output.join(METADATA).is_dir(),
		"{METADATA} was not created"
	);
	Ok(())
}

/// コマンドを実行して、前後の空白を除いた出力を返す。
fn output(command: &mut Command) -> Result<String> {
	let program = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {program}. Install Xcode"))?;

	ensure!(
		result.status.success(),
		"{program}: {}",
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}
