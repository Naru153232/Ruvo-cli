//! PATH に複数ある `ruvo` を、新しく入れたもの1つにまとめる。
//!
//! 主な機能
//! - cargo、npm、bun、pnpm、yarn で入れたものを見分け、開発版があればそれを、なければ
//!   一番後に入れたもの（同じ時刻なら版が新しいもの）を残し、ほかは入れた道具で削除する。ソースから入れ直した版が公開版より
//!   古くても、入れたものが残る
//! - 動いているものを削除したときは、残したもので同じコマンドを実行し直す
//! - 入れ方が分からないものと、プロジェクトの依存にあるものは削除しない

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

const PACKAGE: &str = "@ruvodev/cli";

/// 版の3つの数。
type Version = (u64, u64, u64);

/// 入れた道具が分かる導入。
struct Managed {
	/// 実行中の本体がこの中にあれば、この導入が動いている。
	root: PathBuf,
	/// 削除するコマンド。先頭は道具の名前。
	remove: Vec<OsString>,
}

/// PATH で見つけた `ruvo`。
struct Found {
	entry: PathBuf,
	managed: Option<Managed>,
}

/// 区切りを `/` にした文字列。
fn slashed(path: &Path) -> String {
	path.to_string_lossy().replace('\\', "/")
}

/// Windows の npm などは `.cmd` なので、名前に付ける。
fn tool(name: &str) -> OsString {
	if cfg!(windows) && !matches!(name, "cargo" | "bun") {
		format!("{name}.cmd").into()
	} else {
		name.into()
	}
}

fn managed(root: PathBuf, name: &str, arguments: &[OsString]) -> Option<Managed> {
	let root = root.canonicalize().unwrap_or(root);
	let remove = std::iter::once(tool(name))
		.chain(arguments.iter().cloned())
		.collect();

	Some(Managed { root, remove })
}

fn words(words: &[&str]) -> Vec<OsString> {
	words.iter().map(OsString::from).collect()
}

/// Cargo の本体を入れる既定のルート。
pub(crate) fn cargo_home() -> Option<PathBuf> {
	env::var_os("CARGO_HOME")
		.map(PathBuf::from)
		.or_else(|| env::home_dir().map(|home| home.join(".cargo")))
}

/// PATH の名前と、その実体の場所から、入れた道具を見分ける。
fn classify(entry: &Path, real: &Path) -> Option<Managed> {
	let folder = entry.parent()?;
	let cargo = cargo_home()
		.filter(|home| home.join("bin").canonicalize().ok() == folder.canonicalize().ok());

	if let Some(home) = cargo {
		let mut arguments = words(&["uninstall", "--root"]);

		arguments.push(home.into_os_string());
		arguments.push("ruvo-cli".into());
		return managed(real.to_path_buf(), "cargo", &arguments);
	}

	let text = slashed(real);
	// 大文字と小文字の違いを無視して探す。ASCII だけを変えるので、位置は変わらない。
	let lower = text.to_ascii_lowercase();
	let parent = slashed(folder).to_ascii_lowercase();
	let within = |marker: &str| {
		lower
			.find(marker)
			.map(|start| PathBuf::from(&text[..start + marker.len()]))
	};
	let bun = words(&["remove", "-g", PACKAGE]);

	if let Some(root) = within("/install/global/node_modules") {
		return managed(root, "bun", &bun);
	}

	// Windows の bun は `.bun/bin` に実行ファイルの代理を置く。
	if parent.ends_with("/.bun/bin") {
		let root = folder.parent()?.join("install/global/node_modules");

		return managed(root, "bun", &bun);
	}

	if let Some(root) = within("/yarn/global/node_modules") {
		return managed(root, "yarn", &words(&["global", "remove", PACKAGE]));
	}

	let pnpm = words(&["remove", "-g", PACKAGE]);

	if let Some(root) = within("/pnpm/global") {
		return managed(root, "pnpm", &pnpm);
	}

	// pnpm の代理はシェルスクリプトで、実体をたどれない。
	if parent.ends_with("/pnpm") {
		return managed(folder.join("global"), "pnpm", &pnpm);
	}

	if parent.ends_with("/pnpm/bin") {
		return managed(folder.parent()?.join("global"), "pnpm", &pnpm);
	}

	let (prefix, root) = if let Some(start) = text.find("/lib/node_modules/@ruvodev/cli/") {
		let prefix = PathBuf::from(&text[..start]);
		let root = prefix.join("lib/node_modules");

		(prefix, root)
	} else if cfg!(windows) && folder.join("node_modules/@ruvodev/cli").is_dir() {
		(folder.to_path_buf(), folder.join("node_modules"))
	} else {
		return None;
	};
	let mut arguments = words(&["uninstall", "-g", "--prefix"]);

	arguments.push(prefix.into_os_string());
	arguments.push(PACKAGE.into());
	managed(root, "npm", &arguments)
}

/// 利用者の PATH にある `ruvo` を、使われる順に返す。同じ導入は1つにする。
fn on_path() -> Vec<Found> {
	let names: &[&str] = if cfg!(windows) {
		&["ruvo.exe", "ruvo.cmd"]
	} else {
		&["ruvo"]
	};
	let mut reals = Vec::new();
	let mut found: Vec<Found> = Vec::new();

	for folder in env::split_paths(&crate::install::original_path()) {
		// `bun run` などが足すプロジェクトの依存は、まとめる対象にしない。
		if slashed(&folder).contains("/node_modules/") {
			continue;
		}

		for name in names {
			let entry = folder.join(name);

			if !entry.is_file() {
				continue;
			}

			let Ok(real) = entry.canonicalize() else {
				continue;
			};

			if reals.contains(&real) {
				continue;
			}

			let managed = classify(&entry, &real);

			reals.push(real);

			let repeated = managed.as_ref().is_some_and(|new| {
				found
					.iter()
					.filter_map(|other| other.managed.as_ref())
					.any(|other| other.root == new.root)
			});

			if !repeated {
				found.push(Found { entry, managed });
			}
		}
	}

	found
}

/// `ruvo <版>` の出力から版を読む。
fn parse_version(output: &str) -> Option<Version> {
	output.split_whitespace().find_map(|word| {
		let mut numbers = word.split('.').map(str::parse::<u64>);

		match (numbers.next(), numbers.next(), numbers.next()) {
			(Some(Ok(major)), Some(Ok(minor)), Some(Ok(patch))) => Some((major, minor, patch)),
			_ => None,
		}
	})
}

/// 別の `ruvo` を起動するコマンド。今の起動役が渡した設定は引き継がない。
fn other(entry: &Path) -> Command {
	let mut command = Command::new(entry);

	command
		.env("RUVO_NO_CONSOLIDATE", "1")
		.env_remove("RUVO_CLI_INSTALLER");

	// 起動役が本体に合わせて指定した SDK は、削除した導入の中を指すことがある。
	if env::var_os("RUVO_SOURCE")
		.is_some_and(|source| slashed(Path::new(&source)).contains("/node_modules/"))
	{
		command.env_remove("RUVO_SOURCE");
	}

	command
}

/// 開発版か、入れた時刻、版。起動できないものは `None` にして、残す側にも削除する側にもしない。
fn version_of(entry: &Path) -> Option<(bool, SystemTime, Version)> {
	let output = other(entry)
		.arg("version")
		.env("RUVO_NO_UPDATE", "1")
		.output()
		.ok()
		.filter(|output| output.status.success())?;
	let printed = String::from_utf8_lossy(&output.stdout);
	let version = parse_version(&printed)?;
	// クローンから入れたものは `0.1.0 (dev.3 1a2b3c4)` のように表示する。
	let development = printed.contains("(dev");
	// npm の中身の時刻は固定で、入れ直しでリンクが残る道具もあるので、PATH に置いた名前と
	// 実体の新しい方を使う。
	let installed = [entry.symlink_metadata(), entry.metadata()]
		.into_iter()
		.filter_map(|metadata| metadata.and_then(|metadata| metadata.modified()).ok())
		.max()
		.unwrap_or(SystemTime::UNIX_EPOCH);

	Some((development, installed, version))
}

fn text(version: Version) -> String {
	format!("{}.{}.{}", version.0, version.1, version.2)
}

/// 削除のコマンドを、利用者が実行できる1行にする。
fn line(command: &[OsString]) -> String {
	command
		.iter()
		.map(|word| word.to_string_lossy())
		.collect::<Vec<_>>()
		.join(" ")
}

/// 残すもので、同じコマンドを実行し直す。戻るのは起動できなかったときだけ。
fn restart(entry: &Path) {
	let mut command = other(entry);

	command.args(env::args_os().skip(1));

	#[cfg(unix)]
	let _ = std::os::unix::process::CommandExt::exec(&mut command);

	#[cfg(not(unix))]
	if let Ok(status) = command.status() {
		std::process::exit(status.code().unwrap_or(1));
	}
}

/// 残したものより前に別の `ruvo` があると、版が変わらないので知らせる。
fn report_shadow(kept: &Path) {
	let found = on_path();

	if found.first().is_none_or(|first| first.entry == kept) {
		return;
	}

	eprintln!("Another ruvo comes first on PATH, so the version you run does not change");

	for one in &found {
		eprintln!("  {}", one.entry.display());
	}

	eprintln!("Remove the ones you do not use, then open a new terminal");
}

/// PATH の `ruvo` を1つにまとめる。`upgraded` は更新の直後で、実行し直さず、
/// まとめられずに残ったものを知らせる。
pub fn run(upgraded: bool) {
	let skip = ["CI", "RUVO_NO_CONSOLIDATE", "RUVO_NO_INSTALL", "RUVO_BIN"]
		.iter()
		.any(|name| env::var_os(name).is_some());

	if skip {
		return;
	}

	let found = on_path();

	// 1つだけなら版を調べる時間もかけない。
	if !upgraded && found.iter().filter(|one| one.managed.is_some()).count() < 2 {
		return;
	}

	let installs: Vec<_> = found
		.iter()
		.filter_map(|one| {
			let managed = one.managed.as_ref()?;

			Some((version_of(&one.entry)?, &one.entry, managed))
		})
		.collect();
	let Some(&(kept, kept_entry, _)) = installs.iter().max_by_key(|install| install.0) else {
		return;
	};
	// 削除すると実体の場所を調べられなくなるので、先に調べる。
	let current = env::current_exe().and_then(|path| path.canonicalize()).ok();
	let mut replaced = false;
	let mut removed = false;

	for &((_, _, version), entry, managed) in &installs {
		if entry == kept_entry {
			continue;
		}

		let running = current
			.as_ref()
			.is_some_and(|path| path.starts_with(&managed.root));

		replaced |= running;

		// Windows は実行中のファイルを削除できず、途中まで消えることがある。
		let success = !(cfg!(windows) && running)
			&& Command::new(&managed.remove[0])
				.args(&managed.remove[1..])
				.stdout(std::io::stderr())
				.status()
				.is_ok_and(|status| status.success());

		if success {
			removed = true;
			eprintln!(
				"Removed ruvo {} at {}. Using ruvo {} at {}",
				text(version),
				entry.display(),
				text(kept.2),
				kept_entry.display()
			);
		} else {
			eprintln!(
				"Could not remove the old ruvo at {}. Run: {}",
				entry.display(),
				line(&managed.remove)
			);
		}
	}

	if removed {
		eprintln!("If the old version still runs, open a new terminal");
	}

	if upgraded {
		report_shadow(kept_entry);
	} else if replaced {
		restart(kept_entry);
	}
}
