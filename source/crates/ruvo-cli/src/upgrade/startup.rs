//! インストールした開発版だけ、アプリを準備する前にクローンの配信元を確認する。
//! 利用者の作業中のブランチや明示したソース、テスト用バイナリは更新しない。

use std::env;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{git_output, reinstall_and_restart, source_version};
use crate::args::Command as Action;
use crate::{consolidate, deps};

/// npm の起動役と同じく、機械向けの出力とキャッシュ限定の実行には介入しない。
fn enabled(action: &Action) -> bool {
	match action {
		Action::Dev { frozen, .. } => !frozen,
		Action::Build { json, .. } | Action::Lint { json, .. } | Action::Check { json, .. } => {
			!json
		}
		Action::Test(test) => !test.json && !test.frozen,
		Action::Setup { .. } => true,
		_ => false,
	}
}

/// 手元でビルドしただけの CLI で利用者のインストールを置き換えない。
fn installed() -> Option<PathBuf> {
	let root = env::var_os("CARGO_INSTALL_ROOT")
		.map(PathBuf::from)
		.or_else(consolidate::cargo_home)?;
	let binary = root.join("bin/ruvo").canonicalize().ok()?;

	(binary == env::current_exe().ok()?.canonicalize().ok()?).then_some(binary)
}

/// Git の機械向け出力から、作業も未送信コミットもない main の ID だけを取り出す。
fn clean_main(status: &str) -> Option<&str> {
	let mut lines = status.lines();
	let commit = lines.next()?.strip_prefix("# branch.oid ")?;

	if lines.next()? != "# branch.head main"
		|| lines.next()? != "# branch.upstream origin/main"
		|| !lines.next()?.starts_with("# branch.ab +0 -")
		|| lines.next().is_some()
	{
		return None;
	}

	Some(commit)
}

/// 取り込みの前にも確認し、通信の間に変更されたクローンはそのままにする。
fn checkout(source: &Path) -> Option<String> {
	let state = git_output(
		source,
		&[
			"status",
			"--porcelain=v2",
			"--branch",
			"--ahead-behind",
			"--untracked-files=normal",
		],
	)?;

	clean_main(&state).map(str::to_owned)
}

/// 配信元の 1 行だけを確認する。オフラインや認証待ちで通常の起動を止めない。
fn remote_head(source: &Path) -> Option<String> {
	let mut child = Command::new("git")
		.args([
			"ls-remote",
			"--exit-code",
			"--refs",
			"origin",
			"refs/heads/main",
		])
		.current_dir(source)
		.env("GIT_TERMINAL_PROMPT", "0")
		.env("GCM_INTERACTIVE", "never")
		.stdin(Stdio::null())
		.stdout(Stdio::piped())
		.stderr(Stdio::null())
		.spawn()
		.ok()?;
	let deadline = Instant::now() + Duration::from_millis(1500);

	while child.try_wait().ok()?.is_none() {
		if Instant::now() >= deadline {
			let _ = child.kill();
			let _ = child.wait();
			return None;
		}

		std::thread::sleep(Duration::from_millis(10));
	}

	let output = child.wait_with_output().ok()?;
	let text = std::str::from_utf8(&output.stdout).ok()?;
	let id = text.trim_end().strip_suffix("\trefs/heads/main")?;

	(output.status.success()
		&& matches!(id.len(), 40 | 64)
		&& id.bytes().all(|ch| ch.is_ascii_hexdigit()))
	.then(|| id.to_owned())
}

/// 確認したコミットまでだけ早送りする。後退、履歴の合流、退避は行わない。
fn fast_forward(source: &Path, old: &str, new: &str) -> bool {
	let fetched = Command::new("git")
		.args([
			"fetch",
			"--quiet",
			"--no-tags",
			"--no-recurse-submodules",
			"origin",
			"refs/heads/main",
		])
		.current_dir(source)
		.env("GIT_TERMINAL_PROMPT", "0")
		.env("GCM_INTERACTIVE", "never")
		.output();

	fetched.is_ok_and(|out| out.status.success())
		&& checkout(source).as_deref() == Some(old)
		&& git_output(source, &["merge-base", "--is-ancestor", old, new]).is_some()
		&& git_output(
			source,
			&[
				"merge",
				"--ff-only",
				"--quiet",
				"--no-autostash",
				"--no-overwrite-ignore",
				new,
			],
		)
		.is_some()
		&& checkout(source).as_deref() == Some(new)
}

/// 新しい版が確認できた場合だけ導入し、同じ引数で再開する。失敗時は現在の本体を使う。
pub(crate) fn before_launch(action: &Action, source: &Path) {
	if !enabled(action) || super::skip_update(source) {
		return;
	}

	let Some(binary) = installed() else {
		return;
	};
	let Ok(lock) = File::open(&binary) else {
		return;
	};

	// 同じ実行ファイルで複数の端末を起動しても、更新を担当するのは一つだけ。
	if lock.try_lock().is_err() {
		return;
	}

	let Some(local) = checkout(source) else {
		return;
	};
	let Some(remote) = remote_head(source) else {
		return;
	};

	if local != remote && !fast_forward(source, &local, &remote) {
		return;
	}

	let Some(new) = source_version(source) else {
		return;
	};
	let old = env!("CARGO_PKG_VERSION");

	if (Some(remote.as_str()) == option_env!("RUVO_BUILD_COMMIT") && new == old)
		|| !deps::number(&new)
			.zip(deps::number(old))
			.is_some_and(|(new, old)| new >= old)
	{
		return;
	}

	reinstall_and_restart(source, &new);
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 追跡先なし、機能ブランチ、未送信、編集中、未追跡は起動時に更新しない。
	#[test]
	fn automatic_update_only_tracks_clean_main() {
		let status = "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +0 -0";

		assert_eq!(clean_main(status), Some("abc"));
		assert_eq!(clean_main(&status.replace("-0", "-5")), Some("abc"));

		for changed in [
			status.replace("head main", "head feature"),
			status.replace("origin/main", "fork/main"),
			status.replace("+0", "+1"),
			format!("{status}\n? local"),
			format!("{status}\n1 .M changed"),
			"# branch.oid abc\n# branch.head main".to_owned(),
		] {
			assert_eq!(clean_main(&changed), None);
		}
	}
}
