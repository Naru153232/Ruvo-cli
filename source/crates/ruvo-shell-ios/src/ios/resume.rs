//! ホーム画面などから開き直しても、開発サーバーにつながるようにする。
//!
//! 主な機能
//! - `ruvo dev` から起動したときの接続情報を、アプリ専用の領域に保存する
//! - 環境変数なしで開かれたら、保存した内容を環境変数に戻す

use std::path::PathBuf;

use ruvo_protocol::{DEV_URL_ENV, STORAGE_SCOPE_ENV, TOKEN_ENV};

/// 保存する環境変数。1 行に 1 つ、この順で書く。
const NAMES: [&str; 3] = [DEV_URL_ENV, TOKEN_ENV, STORAGE_SCOPE_ENV];

/// 保存するか、戻す。失敗しても、これまでどおり起動を続ける。
///
/// 環境変数を書き換えるので、ほかのスレッドを作る前に呼ぶ。
pub(super) fn restore() {
	// iOS の HOME はアプリごとの領域を指す。
	let Some(home) = std::env::var_os("HOME") else {
		return;
	};
	let path = PathBuf::from(home).join("Library/ruvo-dev-server");

	if std::env::var_os(DEV_URL_ENV).is_some() {
		let text = NAMES
			.map(|name| std::env::var(name).unwrap_or_default())
			.join("\n");

		if let Err(error) = std::fs::write(&path, text) {
			eprintln!("[warn] {error}");
		}

		return;
	}

	let Ok(text) = std::fs::read_to_string(&path) else {
		return;
	};

	for (name, value) in NAMES.into_iter().zip(text.lines()) {
		if !value.is_empty() {
			// SAFETY: UIKit の起動前で、このプロセスにはメインスレッドしかない。
			unsafe { std::env::set_var(name, value) };
		}
	}
}
