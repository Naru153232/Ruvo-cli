//! アプリ直下の `.env` と `.env.local` から、publicEnv に登録した公開値だけを読む。
//!
//! 値の展開、コマンドの実行、ほかのファイルの読み込みはしない。読んだ値は、このプロセスや
//! 子プロセスの環境変数に設定しない。診断に値と行の内容を含めない。

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use ruvo_compiler::PublicEnv;

/// ファイルの大きさの上限。
const MAX_FILE: u64 = 64 * 1024;
/// 1 つの値の大きさの上限。
const MAX_VALUE: usize = 8 * 1024;

/// 値の読み込み元を決める使い方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
	/// `dev`。プロセスの環境変数、`.env.local`、`.env` の順。
	Development,
	/// `build`、`check`、`test` など。`.env.local` は読まない。
	Build,
}

/// 登録した名前ごとに値を決める。登録がなければ、どのファイルも読まない。
pub fn load(root: &Path, names: &[String], mode: Mode) -> Result<PublicEnv> {
	resolve(root, names, mode, |name| env::var_os(name))
}

/// `load` の本体。環境変数の読み方を差し替えて検査できる。
fn resolve(
	root: &Path,
	names: &[String],
	mode: Mode,
	process: impl Fn(&str) -> Option<OsString>,
) -> Result<PublicEnv> {
	if names.is_empty() {
		return Ok(PublicEnv::new());
	}

	let local = match mode {
		Mode::Development => read(root, ".env.local")?,
		Mode::Build => BTreeMap::new(),
	};
	let shared = read(root, ".env")?;

	names
		.iter()
		.map(|name| {
			let value = match process(name) {
				Some(value) => Some(
					value
						.into_string()
						.ok()
						.with_context(|| format!("The value of {name} is not UTF-8"))?,
				),
				None => local.get(name).or_else(|| shared.get(name)).cloned(),
			};

			ensure!(
				value.as_deref().is_none_or(|value| value.len() <= MAX_VALUE
					&& !value.chars().any(|c| c.is_control() && c != '\t')),
				"The value of {name} must be one line of at most 8 KiB"
			);
			Ok((name.clone(), value))
		})
		.collect()
}

/// 1 つのファイルを読む。なければ空。リンクはたどらない。
fn read(root: &Path, file: &str) -> Result<BTreeMap<String, String>> {
	let path = root.join(file);
	let metadata = match fs::symlink_metadata(&path) {
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
		other => other.with_context(|| format!("Cannot check {}", path.display()))?,
	};

	ensure!(
		metadata.is_file() && metadata.len() <= MAX_FILE,
		"{file} must be a regular file of at most 64 KiB"
	);
	let mut bytes = Vec::new();

	File::open(&path)?
		.take(MAX_FILE + 1)
		.read_to_end(&mut bytes)?;
	ensure!(
		bytes.len() as u64 <= MAX_FILE,
		"{file} must be a regular file of at most 64 KiB"
	);
	let Ok(text) = String::from_utf8(bytes) else {
		bail!("{file} is not UTF-8");
	};

	parse(file, &text)
}

/// `NAME=値` の行を読む。引用符の中はそのままの文字で、エスケープと複数行はない。
fn parse(file: &str, text: &str) -> Result<BTreeMap<String, String>> {
	let mut values = BTreeMap::new();

	for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
		let line = line.trim();
		let number = index + 1;

		if line.is_empty() || line.starts_with('#') {
			continue;
		}

		let line = line.strip_prefix("export ").unwrap_or(line);
		let pair = line
			.split_once('=')
			.map(|(name, value)| (name.trim(), value.trim()));
		let Some((name, raw)) = pair.filter(|(name, _)| {
			!name.is_empty()
				&& !name.starts_with(|c: char| c.is_ascii_digit())
				&& name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
		}) else {
			bail!("{file} line {number} is not NAME=value");
		};

		let value = match raw.chars().next() {
			Some(quote @ ('"' | '\'')) => {
				let closed = raw[1..].split_once(quote).filter(|(_, rest)| {
					let rest = rest.trim_start();

					rest.is_empty() || rest.starts_with('#')
				});
				let Some((value, _)) = closed else {
					bail!("{file} line {number} has a quote that does not close");
				};

				value
			}
			_ => {
				// 空白の後の `#` からはコメント。
				let end = raw
					.match_indices('#')
					.find(|(at, _)| *at == 0 || raw[..*at].ends_with([' ', '\t']))
					.map_or(raw.len(), |(at, _)| at);

				raw[..end].trim_end()
			}
		};

		ensure!(
			values.insert(name.to_owned(), value.to_owned()).is_none(),
			"{file} line {number} sets a name that an earlier line already set"
		);
	}

	Ok(values)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 架空の名前と値で、優先順位と引用符を確かめる。
	#[test]
	fn precedence_and_quotes() {
		let dir = tempfile::tempdir().unwrap();

		fs::write(
			dir.path().join(".env"),
			"\u{feff}# comment\r\nRUVO_PUBLIC_A=shared\r\nRUVO_PUBLIC_B=shared # note\nexport RUVO_PUBLIC_C=\"a # b $HOME \\n\"\nRUVO_PUBLIC_D=\nRUVO_PUBLIC_E='x' # note\nSERVER_ONLY=dummy\nRUVO_PUBLIC_F=a#b\n",
		)
		.unwrap();
		fs::write(dir.path().join(".env.local"), "RUVO_PUBLIC_A=local\n").unwrap();
		let names: Vec<String> = ["A", "B", "C", "D", "E", "F", "G"]
			.map(|name| format!("RUVO_PUBLIC_{name}"))
			.to_vec();
		let load = |mode| {
			resolve(dir.path(), &names, mode, |name| {
				(name == "RUVO_PUBLIC_B").then(|| "process".into())
			})
			.unwrap()
		};
		let dev = load(Mode::Development);
		let value = |name: &str| dev[&format!("RUVO_PUBLIC_{name}")].as_deref();

		assert_eq!(value("A"), Some("local"));
		assert_eq!(value("B"), Some("process"));
		assert_eq!(value("C"), Some("a # b $HOME \\n"));
		assert_eq!(value("D"), Some(""));
		assert_eq!(value("E"), Some("x"));
		assert_eq!(value("F"), Some("a#b"));
		assert_eq!(value("G"), None);
		assert_eq!(dev.len(), names.len());
		assert_eq!(
			load(Mode::Build)["RUVO_PUBLIC_A"].as_deref(),
			Some("shared")
		);
	}

	/// 誤りは行の番号だけを示し、値を含めない。
	#[test]
	fn errors_hide_values() {
		for text in [
			"marker-value",
			"A='marker-value",
			"A=1\nA=marker-value",
			"A=\"x\" marker-value",
			"1A=marker-value",
		] {
			let error = parse(".env", text).unwrap_err().to_string();

			assert!(
				error.contains("line") && !error.contains("marker"),
				"{error}"
			);
		}

		let dir = tempfile::tempdir().unwrap();
		let names = ["RUVO_PUBLIC_A".to_owned()];

		// 登録がなければ、壊れたファイルがあっても読まない。
		fs::write(dir.path().join(".env"), "broken").unwrap();
		assert!(load(dir.path(), &[], Mode::Build).unwrap().is_empty());
		assert!(resolve(dir.path(), &names, Mode::Build, |_| None).is_err());
	}
}
