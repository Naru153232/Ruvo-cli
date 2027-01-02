//! `ruvo upgrade`: CLI 本体を新しくする。
//!
//! npm、bun、pnpm、yarn で入れたものは、起動役 (`ruvo.mjs`) が本体を起動する前に更新する。
//! ここでは、クローンから `cargo install` した本体を扱う。

use std::collections::VecDeque;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::package_manager::Progress;
use crate::{cache, consolidate, deps};

mod startup;
pub(crate) use startup::before_launch;

/// 失敗の表示に残す cargo の出力の行数。
const LOG_LINES: usize = 500;

/// コマンドを実行し、失敗したら中止する。
fn run_in(folder: &Path, program: &str, args: &[&str]) -> Result<()> {
	let status = Command::new(program)
		.args(args)
		.current_dir(folder)
		.status()
		.with_context(|| format!("Cannot start {program}"))?;

	ensure!(
		status.success(),
		"{program} failed. Check the messages above"
	);
	Ok(())
}

/// 符号なしの十進数だけを受け付け、壊れた記録や 32 ビットの上限からは 1 に戻す。
fn record_build(home: &Path) -> u32 {
	let file = home.join("dev-build");
	let number = fs::read_to_string(&file)
		.ok()
		.and_then(|text| {
			let digits = text.trim_matches([' ', '\t', '\r', '\n']);

			digits.bytes().all(|b| b.is_ascii_digit()).then_some(())?;
			digits.parse::<u32>().ok()?.checked_add(1)
		})
		.unwrap_or(1);

	// 番号を残せなくても、入れ直しは続ける。
	let _ = fs::create_dir_all(home).and_then(|()| fs::write(file, number.to_string()));
	number
}

/// 次の開発版の名前。`scripts/lib/dev-version.ts` と共通の試験データで形式を確かめる。
fn dev_version(source: &Path) -> String {
	let number = cache::ruvo_home().map_or(1, |home| record_build(&home));

	match head(source) {
		Some(commit) => format!("dev.{number} {commit}"),
		None => format!("dev.{number}"),
	}
}

/// rustup が選択中の版を返せないときは、pull 後の固定版を使う。
fn pinned_channel(source: &Path) -> Option<String> {
	let text = fs::read_to_string(source.join("rust-toolchain.toml")).ok()?;
	let mut toolchain = false;
	for line in text.lines().map(str::trim) {
		if line.starts_with('[') {
			toolchain = line == "[toolchain]";
		} else if toolchain
			&& let Some((key, value)) = line.split_once('=')
			&& key.trim() == "channel"
		{
			let (channel, _) = value.trim_start().strip_prefix('"')?.split_once('"')?;
			return (!channel.is_empty()).then(|| channel.to_owned());
		}
	}
	None
}

/// rustup を経由しない cargo には選択子を渡さない。
fn cargo_selector(source: &Path, name: &str) -> Option<String> {
	let selector = format!("+{name}");
	let probe = Command::new("cargo")
		.arg(&selector)
		.arg("--version")
		.current_dir(source)
		.output()
		.ok()?;
	probe.status.success().then_some(selector)
}

/// rustup の指定を優先し、ホスト名付きの指定が使えない場合も固定版を試す。
fn cargo_toolchain(source: &Path) -> Option<String> {
	let active = Command::new("rustup")
		.args(["show", "active-toolchain"])
		.current_dir(source)
		.output()
		.ok()
		.filter(|active| active.status.success())
		.and_then(|active| String::from_utf8(active.stdout).ok());
	let name = active
		.as_deref()
		.and_then(|text| text.split_whitespace().next());
	if let Some(selector) = name.and_then(|version| cargo_selector(source, version)) {
		return Some(selector);
	}

	let channel = pinned_channel(source)?;
	if name == Some(channel.as_str()) {
		return None;
	}
	cargo_selector(source, &channel)
}

/// cargo の行がコンパイルの開始なら、クレート名を返す。
fn compiling(line: &str) -> Option<&str> {
	line.trim_start()
		.strip_prefix("Compiling ")?
		.split_whitespace()
		.next()
}

/// cargo の出力はためておき、コンパイル中の数とクレート名を 1 行で出す。
/// 失敗したときだけ、ためた出力の最後を表示する。
fn run_with_progress(command: &mut Command) -> Result<ExitStatus> {
	// 行を読み取るので、色と進み具合の棒は出させない。
	let mut child = command
		.env("CARGO_TERM_COLOR", "never")
		.env("CARGO_TERM_PROGRESS_WHEN", "never")
		.stderr(Stdio::piped())
		.spawn()
		.context("Cannot start cargo")?;
	let output = child.stderr.take().context("Cannot start cargo")?;
	let detail = Arc::new(Mutex::new(String::new()));
	let progress = Progress::labeled("Compiling ruvo", Arc::clone(&detail));
	let mut log = VecDeque::new();
	let mut count = 0;

	for line in BufReader::new(output).split(b'\n') {
		// 読めなくなっても、cargo の終了は待つ。
		let Ok(line) = line else {
			break;
		};
		let line = String::from_utf8_lossy(&line).into_owned();

		if let Some(name) = compiling(&line) {
			count += 1;

			if let Ok(mut detail) = detail.lock() {
				*detail = format!("({count}) {name}");
			}
		}

		if log.len() == LOG_LINES {
			log.pop_front();
		}

		log.push_back(line);
	}

	let status = child.wait();

	// 行を消してから、失敗の表示を出す。
	drop(progress);

	let status = status.context("Cannot start cargo")?;

	if !status.success() {
		for line in &log {
			::std::eprintln!("{line}");
		}
	}

	Ok(status)
}

/// クローンのソースから本体を入れる。`compact` なら、端末では進み具合を 1 行にまとめる。
fn install(source: &Path, dev: &str, compact: bool) -> Result<()> {
	let mut command = Command::new("cargo");

	command
		.args(cargo_toolchain(source))
		.args(["install", "--locked", "--path", "crates/ruvo-cli"])
		.env("RUVO_DEV_VERSION", dev)
		.current_dir(source);

	let status = if compact && console::Term::stderr().is_term() {
		run_with_progress(&mut command)?
	} else {
		if compact {
			command.arg("--quiet");
		}

		command.status().context("Cannot start cargo")?
	};

	ensure!(status.success(), "cargo failed. Check the messages above");
	Ok(())
}

/// 手動で pull した後や、前回のビルドに失敗した場合も、実行中の本体と比べる。
fn is_current(source: &Path) -> bool {
	let Some(built) = option_env!("RUVO_BUILD_COMMIT") else {
		return false;
	};

	if built.is_empty()
		|| source_version(source).as_deref() != Some(env!("CARGO_PKG_VERSION"))
		|| git_output(source, &["rev-parse", "--verify", "HEAD"]).as_deref() != Some(built)
	{
		return false;
	}

	!cfg!(windows)
		|| git_output(source, &["rev-parse", "--verify", "@{upstream}"]).as_deref() == Some(built)
}

/// クローンしたソースを確認し、実行中の本体と違うときだけ入れ直す。
pub fn run() -> Result<()> {
	ensure!(
		option_env!("RUVO_DISTRIBUTION").is_none(),
		"Update the way you installed it: npm install -g, bun add -g, pnpm add -g or yarn global add, with @ruvodev/cli@latest"
	);

	let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

	ensure!(
		source.join(".git").exists(),
		"The Ruvo source this ruvo was built from is gone. Run cargo uninstall ruvo-cli, then npm install -g @ruvodev/cli"
	);

	if cfg!(windows) {
		run_in(&source, "git", &["fetch", "--quiet"])?;
	} else {
		run_in(&source, "git", &["pull", "--ff-only", "--quiet"])?;
	}

	if is_current(&source) {
		println!("ruvo {} is up to date", env!("RUVO_VERSION_TEXT"));
		return Ok(());
	}

	// Windows は実行中のファイルを置き換えられないので、手順を示すだけにする。
	if cfg!(windows) {
		println!(
			"Run these in {}: git pull, then cargo install --locked --path crates/ruvo-cli",
			source.display()
		);
		return Ok(());
	}

	install(&source, &dev_version(&source), false)?;

	consolidate::run(true);

	Ok(())
}

/// Git が成功したときだけ標準出力を受け取る。
fn git_output(source: &Path, args: &[&str]) -> Option<String> {
	let output = Command::new("git")
		.args(args)
		.current_dir(source)
		.output()
		.ok()
		.filter(|output| output.status.success())?;

	Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// 開発版の表示に使う短いコミット ID。分からなければ `None`。
fn head(source: &Path) -> Option<String> {
	git_output(source, &["rev-parse", "--short", "HEAD"])
}

/// クローンの SDK の版。
fn source_version(source: &Path) -> Option<String> {
	let text = fs::read_to_string(source.join("packages/ruvo/package.json")).ok()?;
	let package: Value = serde_json::from_str(&text).ok()?;

	package["version"].as_str().map(str::to_owned)
}

/// 自動でクローンを更新しない条件。空の場所でアプリの Git を使わない。
fn skip_update(source: &Path) -> bool {
	cfg!(windows)
		|| option_env!("RUVO_DISTRIBUTION").is_some()
		|| !deps::is_clone(source)
		|| [
			"CI",
			"RUVO_NO_UPDATE",
			"RUVO_NO_INSTALL",
			"RUVO_SOURCE",
			"RUVO_BIN",
			"RUVO_CLI_RESTARTED",
		]
		.iter()
		.any(|name| env::var_os(name).is_some())
}

/// 明示的な `ruvo update` でも、取り込み済みのコミットと実行中の本体を比べる。
pub fn before_update(source: &Path) {
	if skip_update(source) {
		return;
	}

	if let Err(error) = run_in(source, "git", &["pull", "--ff-only", "--quiet"]) {
		eprintln!("Error: {error:#}");
		return;
	}

	if !is_current(source) {
		let version =
			source_version(source).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());

		reinstall_and_restart(source, &version);
	}
}

/// 起動時と明示更新で再起動の処理を共通にする。SDK の準備を止めず、二度目の照会だけを省く。
fn reinstall_and_restart(source: &Path, new: &str) {
	let Ok(binary) = env::current_exe() else {
		return;
	};

	// ビルドは時間がかかるので、変わる版と開発版の番号を先に表示する。
	let dev = dev_version(source);

	println!("ruvo CLI {} → {new} ({dev})", env!("RUVO_VERSION_TEXT"));

	if let Err(error) = install(source, &dev, true) {
		eprintln!("Error: {error:#}");
		return;
	}

	let mut child = Command::new(binary);

	child
		.args(env::args_os().skip(1))
		.env("RUVO_CLI_RESTARTED", "1");

	// 端末の入力・Ctrl+C とプロセス ID を引き継ぐ。
	#[cfg(unix)]
	{
		use std::os::unix::process::CommandExt;

		let error = child.exec();

		eprintln!("Cannot restart ruvo: {error}");
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// コンパイルの行だけからクレート名を取る。
	#[test]
	fn reads_the_crate_being_compiled() {
		assert_eq!(compiling("   Compiling serde v1.0.0"), Some("serde"));
		assert_eq!(compiling("  Installing ruvo-cli v0.1.30"), None);
	}

	/// scripts/verify-dev-build.ts と同じ初期値で、読み取りと書き戻しを確認する。
	#[test]
	fn records_the_same_build_as_the_installer() -> Result<()> {
		let data = include_str!("../tests/fixtures/dev-version.json");
		let cases: Vec<(Option<String>, u32)> = serde_json::from_str(data)?;
		let home = tempfile::tempdir()?;
		let file = home.path().join("dev-build");

		for (previous, expected) in cases {
			if let Some(value) = &previous {
				fs::write(&file, value)?;
			} else if file.exists() {
				fs::remove_file(&file)?;
			}

			assert_eq!(record_build(home.path()), expected, "{previous:?}");
			assert_eq!(fs::read_to_string(&file)?, expected.to_string());
		}

		assert_eq!(record_build(&file), 1);
		Ok(())
	}
}
