//! ストアに出すためのアカウントと鍵をそろえ、作った配布物を送る。
//!
//! 主な機能
//! - 一度入力した値は `RUVO_HOME` に覚え、次からは尋ねない
//! - Apple の合言葉は Xcode が、Android の生成した鍵は `RUVO_HOME/signing` が持つ
//! - 合言葉は引数にも出力にも出さない

pub mod android;
pub mod apple;

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value};

use crate::cache::ruvo_home;

/// 覚えた値のファイル。合言葉は入れない。
fn state_path() -> Result<PathBuf> {
	Ok(ruvo_home()?.join("store.json"))
}

/// 壊れているか、まだなければ空とみなす。
fn state() -> Map<String, Value> {
	state_path()
		.ok()
		.and_then(|path| fs::read(path).ok())
		.and_then(|bytes| serde_json::from_slice(&bytes).ok())
		.unwrap_or_default()
}

/// 前に覚えた値を返す。
fn recall(key: &str) -> Option<String> {
	state()
		.get(key)
		.and_then(Value::as_str)
		.filter(|text| !text.is_empty())
		.map(str::to_owned)
}

/// 次から尋ねないように覚える。
fn remember(key: &str, value: &str) -> Result<()> {
	let mut state = state();

	state.insert(key.to_owned(), Value::String(value.to_owned()));
	write_private(&state_path()?, &serde_json::to_vec_pretty(&state)?)
}

/// 本人だけが読めるファイルを作る。
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
	let parent = path.parent().context("The path has no parent folder")?;

	fs::create_dir_all(parent)?;
	// 一時ファイルは本人だけが読める権限で作られる。
	let mut file = tempfile::NamedTempFile::new_in(parent)?;

	file.write_all(bytes)?;
	file.persist(path)?;
	Ok(())
}

/// 端末で 1 行を尋ねる。空の答えは受け付けない。
fn ask(question: &str) -> Result<String> {
	eprintln!("{question}");
	let mut answer = String::new();

	io::stdin().lock().read_line(&mut answer)?;
	let answer = answer.trim();

	ensure!(!answer.is_empty(), "No answer was entered");
	Ok(answer.to_owned())
}
