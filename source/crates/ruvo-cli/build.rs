//! `ruvo version` に出す版の文字列を決める。
//!
//! 手元で入れた本体は `0.1.0 (dev.3 1a2b3c4)` のように開発版の番号を付け、
//! 配布用 (`RUVO_DISTRIBUTION`) は版だけにする。

use std::env;
use std::path::Path;
use std::process::Command;

/// Git のないソース配布物でもビルドできるよう、取得できない場合は記録を省く。
fn git(args: &[&str]) -> Option<String> {
	let output = Command::new("git").args(args).output().ok()?;

	output
		.status
		.success()
		.then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// 表示用の短い ID とは別に、直接 cargo install した場合も完全な ID を記録する。
fn record_commit() {
	if !Path::new("../../.git").exists() {
		return;
	}

	let Some(commit) = git(&["rev-parse", "--verify", "HEAD"]) else {
		return;
	};

	println!("cargo:rustc-env=RUVO_BUILD_COMMIT={commit}");

	// ブランチの切り替えと同じブランチの更新を追う。worktree では参照の置き場所が異なる。
	let branch = git(&["symbolic-ref", "-q", "HEAD"]);

	for name in ["HEAD", "logs/HEAD", "packed-refs"]
		.into_iter()
		.chain(branch.as_deref())
	{
		if let Some(path) = git(&["rev-parse", "--git-path", name])
			&& Path::new(&path).is_file()
		{
			println!("cargo:rerun-if-changed={path}");
		}
	}
}

/// 版の文字列を `RUVO_VERSION_TEXT` として本体に渡す。
fn main() {
	println!("cargo:rerun-if-changed=build.rs");
	println!("cargo:rerun-if-env-changed=RUVO_DEV_VERSION");
	println!("cargo:rerun-if-env-changed=RUVO_DISTRIBUTION");

	let mut version = env::var("CARGO_PKG_VERSION").unwrap_or_default();

	if env::var_os("RUVO_DISTRIBUTION").is_none() {
		record_commit();

		match env::var("RUVO_DEV_VERSION") {
			Ok(dev) => version.push_str(&format!(" ({dev})")),
			Err(_) => version.push_str(" (dev)"),
		}
	}

	println!("cargo:rustc-env=RUVO_VERSION_TEXT={version}");
}
