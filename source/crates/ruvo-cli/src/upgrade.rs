//! `ruvo upgrade`: CLI 本体を新しくする。
//!
//! npm、bun、pnpm、yarn で入れたものは、起動役 (`ruvo.mjs`) が本体を起動する前に更新する。
//! ここでは、クローンから `cargo install` した本体を扱う。

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::consolidate;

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

	consolidate::run(true);

	Ok(())
}
