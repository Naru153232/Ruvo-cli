//! キャッシュの一覧、保存先全体の容量、古いホストの整理を同じコマンドで選ぶ。

use std::path::Path;

use anyhow::Result;

use super::{guard, list, prune, usage};
use crate::platform::Platform;

/// 容量を指定しなければ、選んだ範囲でホストを合計 1 GiB までにする案を表示する。
const DEFAULT_MIB: u32 = 1024;

/// 既定の一覧と容量測定は読み取り専用。削除は整理と実行の両方を指定した場合だけ。
#[derive(clap::Args)]
pub(crate) struct Options {
	/// Limit listing and cleanup of hosts to one target
	platform: Option<Platform>,
	/// Verify artifacts against the hashes recorded when saved
	#[arg(long, conflicts_with_all = ["usage", "prune"])]
	verify: bool,
	/// Total the file lengths of all hosts and Cargo intermediates
	#[arg(long, conflicts_with_all = ["platform", "prune"])]
	usage: bool,
	/// Keep the latest of each build type and list older ones as candidates (default 1024 MiB)
	#[arg(long)]
	prune: bool,
	/// Target total size of hosts after cleanup. 0 still keeps the latest of each type
	#[arg(long, requires = "prune", value_name = "MIB")]
	limit_mib: Option<u32>,
	/// Recompute candidates and actually delete old hosts that pass verification
	#[arg(long, requires = "prune")]
	apply: bool,
	/// Output check results in a machine-readable form
	#[arg(long)]
	json: bool,
}

impl Options {
	/// ホストを使用中のプロセスと競合するのは実際に削除するときだけ。
	pub(crate) fn run(self, home: &Path) -> Result<()> {
		let base = home.join("engines");

		if self.prune {
			let limit = u64::from(self.limit_mib.unwrap_or(DEFAULT_MIB)) * 1024 * 1024;

			return prune::run(&base, self.platform, limit, self.apply, self.json);
		}

		let _lease = if guard::directory(&base)? {
			Some(guard::lock(&base, false)?)
		} else {
			None
		};

		if self.usage {
			usage::show(home, self.json)
		} else {
			list(home, self.platform, self.verify, self.json)
		}
	}
}
