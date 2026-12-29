//! `ruvo upgrade`: CLI 本体を新しくする。
//!
//! npm、bun、pnpm、yarn で入れたものは、起動役 (`ruvo.mjs`) が本体を起動する前に更新する。
//! ここでは、クローンから `cargo install` した本体を扱う。

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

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

/// PATH にある `ruvo` を、使われる順に返す。
fn on_path() -> Vec<PathBuf> {
	let name = if cfg!(windows) { "ruvo.exe" } else { "ruvo" };
	let path = env::var_os("PATH").unwrap_or_default();

	env::split_paths(&path)
		.map(|folder| folder.join(name))
		.filter(|file| file.is_file())
		.collect()
}

/// 更新した本体より前に別の `ruvo` があると、版が変わらないので知らせる。
fn report_shadow(installed: &Path) {
	let found = on_path();
	let Some(first) = found.first() else {
		return;
	};

	if first.canonicalize().ok() == installed.canonicalize().ok() {
		return;
	}

	println!("Another ruvo comes first on PATH, so the version you run does not change");

	for file in &found {
		println!("  {}", file.display());
	}

	println!("Remove the ones you do not use, then open a new terminal");
}

/// クローンしたソースを更新して、入れ直す。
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

	// Windows は実行中のファイルを置き換えられないので、手順を示すだけにする。
	if cfg!(windows) {
		println!(
			"Run these in {}: git pull, then cargo install --locked --path crates/ruvo-cli",
			source.display()
		);
		return Ok(());
	}

	run_in(&source, "git", &["pull", "--ff-only"])?;
	run_in(
		&source,
		"cargo",
		&["install", "--locked", "--path", "crates/ruvo-cli"],
	)?;

	let cargo_home = env::var_os("CARGO_HOME")
		.map(PathBuf::from)
		.or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")));

	if let Some(cargo_home) = cargo_home {
		report_shadow(&cargo_home.join("bin/ruvo"));
	}

	Ok(())
}
