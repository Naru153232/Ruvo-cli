//! 保存先は OS が管理するアプリの領域に限り、開発時と同梱時の識別子を分ける。

use std::path::PathBuf;

use objc2_foundation::{NSBundle, NSHomeDirectory};
pub use ruvo_storage::FileStorage;

/// アプリがデータを保存できる基準ディレクトリ。
fn base() -> PathBuf {
	PathBuf::from(NSHomeDirectory().to_string()).join("Library/Application Support")
}

/// 開発時の保存先は CLI が渡したプロジェクトの識別値から選ぶ。
pub fn project_storage() -> Option<FileStorage> {
	let scope = std::env::var(ruvo_protocol::STORAGE_SCOPE_ENV).ok()?;

	FileStorage::for_project(base(), &scope)
}

/// 同梱版では環境変数を使わず、OS から取得したバンドル識別子を使う。
pub fn application_storage() -> Option<FileStorage> {
	let id = NSBundle::mainBundle().bundleIdentifier()?;

	FileStorage::new(base(), &format!("app-{id}"))
}
