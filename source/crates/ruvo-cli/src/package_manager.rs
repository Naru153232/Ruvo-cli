//! アプリのパッケージ管理の道具 (npm、bun、yarn、pnpm) の選択と実行。
//!
//! 選ぶ順は、`--package-manager` と `RUVO_PACKAGE_MANAGER` の指定、package.json の
//! `packageManager`、ロックファイル、CLI を起動または導入した道具、使える道具。

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

/// 使える道具。指定がなく手掛かりもないときは、この順に探す。
pub const NAMES: [&str; 4] = ["npm", "bun", "pnpm", "yarn"];

/// ロックファイルと道具の対応。npm の後に別の道具を使い始めた場合を考え、npm は最後にする。
const LOCKS: [(&str, &str); 5] = [
	("bun.lock", "bun"),
	("bun.lockb", "bun"),
	("pnpm-lock.yaml", "pnpm"),
	("yarn.lock", "yarn"),
	("package-lock.json", "npm"),
];

/// 利用者がコマンドで指定した道具。
static CHOSEN: OnceLock<String> = OnceLock::new();

/// 道具の表示を、失敗したときだけ出すか。
static QUIET: AtomicBool = AtomicBool::new(false);

/// 以後の実行では、成功した道具の表示を出さない。
pub fn silence() {
	QUIET.store(true, Ordering::Relaxed);
}

/// 道具の表示をためる間、止まって見えないように経過秒数を 1 行で出し、終わると消す。
/// 端末でないときは何も出さない。
pub struct Progress(Option<(Sender<()>, JoinHandle<()>)>);

impl Progress {
	/// 表示を始める。
	pub fn start() -> Self {
		Self::labeled("Checking packages", Default::default())
	}

	/// 見出しを指定して表示を始める。`detail` を書き換えると、次の表示から後ろに添える。
	pub(crate) fn labeled(message: &str, detail: Arc<Mutex<String>>) -> Self {
		let term = console::Term::stderr();

		if !term.is_term() {
			return Self(None);
		}

		let (stop, stopped) = mpsc::channel();
		let message = crate::i18n::tr(message);
		let thread = thread::spawn(move || {
			let started = Instant::now();

			// すぐ終わる処理では、行を出さない。
			if stopped.recv_timeout(Duration::from_secs(1)) != Err(RecvTimeoutError::Timeout) {
				return;
			}

			loop {
				let mut line = format!("{message}… {}s", started.elapsed().as_secs());

				if let Ok(detail) = detail.lock()
					&& !detail.is_empty()
				{
					line = format!("{line} {detail}");
				}

				// 折り返すと行を消しきれないので、端末の幅に収める。
				let width = usize::from(term.size().1).saturating_sub(1);

				let _ = term.clear_line();
				let _ = term.write_str(&console::truncate_str(&line, width, "…"));

				if stopped.recv_timeout(Duration::from_secs(1)) != Err(RecvTimeoutError::Timeout) {
					break;
				}
			}

			let _ = term.clear_line();
		});

		Self(Some((stop, thread)))
	}
}

impl Drop for Progress {
	/// 行を消してから戻る。
	fn drop(&mut self) {
		if let Some((stop, thread)) = self.0.take() {
			let _ = stop.send(());
			let _ = thread.join();
		}
	}
}

/// コマンドの指定を覚える。
pub fn choose(name: String) {
	let _ = CHOSEN.set(name);
}

/// 知っている道具の名前にする。`bun@1.2.0` のような版の指定は除く。
fn known(text: &str) -> Option<&'static str> {
	let name = text.split(['@', '/']).next().unwrap_or_default();

	NAMES.into_iter().find(|known| *known == name)
}

/// アプリか親のフォルダーの、`packageManager` とロックファイルから道具を選ぶ。
fn declared(root: &Path) -> Option<&'static str> {
	for folder in root.ancestors() {
		let field = fs::read_to_string(folder.join("package.json"))
			.ok()
			.and_then(|text| serde_json::from_str::<Value>(&text).ok())
			.and_then(|package| known(package["packageManager"].as_str()?));

		if field.is_some() {
			return field;
		}

		for (lock, name) in LOCKS {
			if folder.join(lock).is_file() {
				return Some(name);
			}
		}
	}

	None
}

/// アプリか親のフォルダーにロックファイルがあるか。
pub fn has_lock(root: &Path) -> bool {
	let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());

	root.ancestors()
		.any(|folder| LOCKS.iter().any(|(lock, _)| folder.join(lock).is_file()))
}

/// 利用者が指定した道具。コマンドの指定がなければ環境変数。
fn requested() -> Option<&'static str> {
	CHOSEN
		.get()
		.cloned()
		.or_else(|| env::var("RUVO_PACKAGE_MANAGER").ok())
		.and_then(|name| known(&name))
}

/// アプリが使う道具を選ぶ。
pub fn select(root: &Path) -> &'static str {
	let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());

	requested()
		.or_else(|| declared(&root))
		// `bunx` などの起動と、起動役が伝える CLI の導入元。
		.or_else(|| {
			["npm_config_user_agent", "RUVO_CLI_INSTALLER"]
				.iter()
				.find_map(|name| known(&env::var(name).ok()?))
		})
		.unwrap_or_else(any)
}

/// アプリに関係なく使う道具。指定がなければ、入っているものから選ぶ。
pub fn any() -> &'static str {
	requested()
		.or_else(|| NAMES.into_iter().find(|name| available(name)))
		.unwrap_or("npm")
}

/// Windows の npm などは .cmd なので、拡張子まで指定する。
pub fn program(name: &str) -> String {
	match name {
		"bun" => name.to_string(),
		_ if cfg!(windows) => format!("{name}.cmd"),
		_ => name.to_string(),
	}
}

/// 道具の版。起動できなければ `None`。
fn version(name: &str) -> Option<String> {
	let output = Command::new(program(name))
		.arg("--version")
		.stderr(Stdio::null())
		.output()
		.ok()?;

	output
		.status
		.success()
		.then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// 道具が使えるか。
fn available(name: &str) -> bool {
	version(name).is_some()
}

/// 依存を新しくするコマンド。yarn は 2 以降で名前が変わる。
pub fn update_command(name: &str) -> &'static str {
	match name {
		"yarn" if version(name).is_some_and(|version| version.starts_with("1.")) => "upgrade",
		"yarn" => "up",
		_ => "update",
	}
}

/// yarn 4 は公開直後の版を断るので、CLI と組になる Ruvo のパッケージだけを対象から外す。
///
/// 利用者が除外の一覧を決めている場合は、上書きしない。
fn allows_new_ruvo(root: &Path) -> bool {
	env::var_os("YARN_NPM_PREAPPROVED_PACKAGES").is_none()
		&& !root.ancestors().any(|folder| {
			fs::read_to_string(folder.join(".yarnrc.yml"))
				.is_ok_and(|text| text.contains("npmPreapprovedPackages"))
		})
}

/// yarn 2 と 3 にはこの設定がなく、知らない設定があると失敗する。
fn has_age_gate() -> bool {
	version("yarn")
		.and_then(|version| version.split('.').next()?.parse::<u32>().ok())
		.is_some_and(|major| major >= 4)
}

/// パッケージ管理の道具を実行する。JSON の出力を壊さないように、表示は標準エラーへ出す。
pub fn run(root: &Path, name: &str, args: &[&str]) -> Result<()> {
	run_with(root, name, args, &[])
}

/// 環境変数を足して実行する。
pub fn run_with(root: &Path, name: &str, args: &[&str], envs: &[(&str, &str)]) -> Result<()> {
	let mut command = Command::new(program(name));

	if name == "yarn" && allows_new_ruvo(root) && has_age_gate() {
		command.env("YARN_NPM_PREAPPROVED_PACKAGES", "@ruvodev/*");
	}

	command
		.envs(envs.iter().copied())
		.args(args)
		.current_dir(root);

	let cannot_start = || {
		format!("Cannot start {name}. Install it, or choose another tool with --package-manager")
	};
	let status = if QUIET.load(Ordering::Relaxed) {
		// 大量の出力をメモリに保持しない。両方の出力を同じ一時ファイルへ送る。
		let mut log = tempfile::tempfile()?;
		let progress = Progress::start();
		let status = command
			.stdin(Stdio::null())
			.stdout(log.try_clone()?)
			.stderr(log.try_clone()?)
			.status();

		// 行を消してから、失敗の表示を出す。
		drop(progress);

		let status = status.with_context(cannot_start)?;

		if !status.success() {
			// 最後の診断を含む 64 KiB だけを表示する。
			let start = log.metadata()?.len().saturating_sub(64 * 1024);

			if start > 0 {
				eprintln!("Showing the last 64 KiB of {name} output");
			}

			log.seek(SeekFrom::Start(start))?;
			io::copy(&mut log, &mut io::stderr().lock())?;
		}

		status
	} else {
		command
			.stdout(Stdio::from(io::stderr()))
			.status()
			.with_context(cannot_start)?
	};

	ensure!(status.success(), "{name} failed. Check the messages above");
	Ok(())
}

/// 書き込めない場所か。ないものは対象にしない。
fn denied(path: &Path) -> bool {
	let result = if path.is_dir() {
		let probe = path.join(format!(".ruvo-write-test-{}", std::process::id()));
		let result = OpenOptions::new().write(true).create_new(true).open(&probe);

		if result.is_ok() {
			let _ = fs::remove_file(&probe);
		}

		result
	} else {
		OpenOptions::new().append(true).open(path)
	};

	result.is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

/// 依存を入れるときに書き込む場所のうち、権限がないもの。
fn blocked(root: &Path) -> Vec<PathBuf> {
	let mut paths = vec![
		root.to_owned(),
		root.join("package.json"),
		root.join("node_modules"),
	];

	paths.extend(LOCKS.iter().map(|(lock, _)| root.join(lock)));

	// sudo で npm を使うと、利用者のキャッシュが管理者のものになる。
	if let Some(home) = env::var_os("HOME") {
		paths.push(Path::new(&home).join(".npm/_cacache"));
	}

	paths.retain(|path| denied(path));
	paths
}

/// シェルにそのまま貼れる形にする。
fn quoted(path: &Path) -> String {
	format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

/// 権限がなくて失敗する場合に、原因と直し方を返す。
pub fn permission_problem(root: &Path) -> Option<String> {
	let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
	let paths = blocked(&root);

	if paths.is_empty() {
		return None;
	}

	let list = paths
		.iter()
		.map(|path| path.display().to_string())
		.collect::<Vec<_>>()
		.join(", ");

	if cfg!(windows) {
		return Some(format!(
			"No permission to write {list}. Check the permissions, or close programs that use it"
		));
	}

	// アプリの中はまとめて直し、外にある場所は個別に直す。
	let mut targets = Vec::new();

	if paths.iter().any(|path| path.starts_with(&root)) {
		targets.push(quoted(&root));
	}

	targets.extend(
		paths
			.iter()
			.filter(|path| !path.starts_with(&root))
			.map(|path| quoted(path)),
	);

	let targets = targets.join(" ");

	Some(format!(
		"No permission to write {list}. This often happens after using sudo. To fix it, run: sudo chown -R \"$(whoami)\" {targets} && chmod -R u+w {targets}"
	))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// テストごとの空のフォルダー。
	fn folder(name: &str) -> PathBuf {
		let path = env::temp_dir().join(format!("ruvo-manager-{name}-{}", std::process::id()));
		let _ = fs::remove_dir_all(&path);

		fs::create_dir_all(path.join("app")).unwrap();
		path
	}

	#[test]
	fn reads_package_manager_and_lock_files() {
		let root = folder("declared");
		let app = root.join("app");

		fs::write(root.join("yarn.lock"), "").unwrap();
		assert_eq!(declared(&app), Some("yarn"));

		fs::write(app.join("package-lock.json"), "{}").unwrap();
		assert_eq!(declared(&app), Some("npm"));

		fs::write(app.join("bun.lock"), "").unwrap();
		assert_eq!(declared(&app), Some("bun"));

		fs::write(
			app.join("package.json"),
			r#"{"packageManager":"pnpm@10.0.0"}"#,
		)
		.unwrap();
		assert_eq!(declared(&app), Some("pnpm"));
		fs::remove_dir_all(root).unwrap();
	}

	#[test]
	fn accepts_only_known_names() {
		assert_eq!(known("bun/1.2.0 npm/? node/v22"), Some("bun"));
		assert_eq!(known("yarn@4.5.0"), Some("yarn"));
		assert_eq!(known("deno"), None);
	}

	#[cfg(unix)]
	#[test]
	fn explains_read_only_lock_file() {
		use std::os::unix::fs::PermissionsExt;

		let root = folder("denied");
		let lock = root.join("app/package-lock.json");

		fs::write(&lock, "{}").unwrap();
		fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).unwrap();

		// 管理者は権限に関係なく書けるので、その場合は調べない。
		if denied(&lock) {
			let problem = permission_problem(&root.join("app")).unwrap();

			assert!(problem.contains("package-lock.json"));
			assert!(problem.contains("sudo chown -R"));
		}

		fs::remove_dir_all(root).unwrap();
	}
}
