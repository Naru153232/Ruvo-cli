//! iOS と macOS のホストが共有する起動処理。画面の組み立てと OS のイベントは各ホストが扱う。
//! 開発版と同梱版の選択は呼び出し側で行い、もう一方のホストの機能には依存しない。
#![cfg(any(target_os = "macos", target_os = "ios"))]

mod boundary;
mod events;
mod requests;
#[cfg(any(feature = "storage", feature = "files"))]
mod storage;

use std::path::{Path, PathBuf};

pub use boundary::{callback, callback_or, on_callback_failure};
pub use events::Events;
use objc2_foundation::NSBundle;
use ruvo_engine::Engine;
use ruvo_js_jsc::JscEngine;
pub use ruvo_js_jsc::set_trace;
use ruvo_platform::{Platform, ScriptError, TextSystem, Viewport, msg};
#[cfg(any(feature = "storage", feature = "files"))]
pub use storage::FileStorage;

/// JavaScriptCore でアプリを動かす。文字の言語設定などは各ホストで済ませておく。
pub type AppleEngine<P, T> = Engine<P, JscEngine, T>;

/// 開発版はプロジェクトの保存先と、開発用の起動方法を対で提供する。
pub mod development {
	#[cfg(any(feature = "storage", feature = "files"))]
	pub use super::storage::project_storage as storage;
	use super::*;

	/// 開発サーバーから最初の更新が届くまで、空の画面で待つ。
	pub fn engine<P: Platform, T: TextSystem>(
		platform: P,
		text: T,
		viewport: Viewport,
	) -> Result<AppleEngine<P, T>, ScriptError> {
		Engine::new(platform, JscEngine::new()?, text, viewport)
	}
}

/// 同梱版はバンドル識別子を使い、配布したコードを起動する。
pub mod packaged {
	#[cfg(any(feature = "storage", feature = "files"))]
	pub use super::storage::application_storage as storage;
	use super::*;

	/// 同梱版はアプリのリソースだけを読み、作業ディレクトリや外部の設定を参照しない。
	pub fn engine<P: Platform, T: TextSystem>(
		platform: P,
		text: T,
		viewport: Viewport,
	) -> Result<AppleEngine<P, T>, ScriptError> {
		let (script, resources) = bundle().map_err(|error| ScriptError {
			message: msg!("app.bundle_read", error),
			..Default::default()
		})?;

		Engine::from_files(
			platform,
			JscEngine::new()?,
			text,
			viewport,
			&script,
			&resources,
		)
	}
}

/// 起動中のアプリの場所を OS に問い合わせる。
fn bundle() -> std::io::Result<(String, Vec<u8>)> {
	let path = NSBundle::mainBundle()
		.resourcePath()
		.ok_or_else(|| std::io::Error::other(msg!("app.no_resources")))?;

	read_files(&PathBuf::from(path.to_string()))
}

/// アプリのスクリプトと、それに対応する素材を両方読めた場合だけ返す。
fn read_files(root: &Path) -> std::io::Result<(String, Vec<u8>)> {
	Ok((
		std::fs::read_to_string(root.join("application.js"))?,
		std::fs::read(root.join("resources.json"))?,
	))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use super::*;
	use std::fs;

	/// ファイルの不足を見逃さず、素材は UTF-8 への変換をせずそのまま渡す。
	#[test]
	fn needs_both_files_in_the_bundle() -> std::io::Result<()> {
		let folder = tempfile::tempdir()?;
		let root = folder.path();

		assert!(read_files(root).is_err());
		fs::write(root.join("application.js"), "/* app */")?;
		assert!(read_files(root).is_err());
		fs::write(root.join("resources.json"), [0, 255])?;
		assert_eq!(read_files(root)?, ("/* app */".into(), vec![0, 255]));
		Ok(())
	}
}
