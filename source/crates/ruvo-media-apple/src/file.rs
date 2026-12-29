//! アプリに含まれる音声を、AVPlayer が読める一時ファイルにする。

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

thread_local! {
	/// このプロセスで最後に付けた番号。
	static LAST: Cell<u64> = const { Cell::new(0) };
}

/// 再生の間だけ残すファイル。手放すと消える。
pub struct TemporaryFile {
	path: PathBuf,
}

impl TemporaryFile {
	/// アプリの一時フォルダーに書く。AVFoundation は拡張子で形式を見分けるので、元のまま付ける。
	pub fn create(extension: &str, bytes: &[u8]) -> io::Result<Self> {
		let number = LAST.get() + 1;

		LAST.set(number);
		let name = format!("ruvo-media-{}-{number}.{extension}", std::process::id());
		let path = std::env::temp_dir().join(name);

		// 前の起動が異常終了して残したファイルは、同じ名前なら置き換えてよい。
		match fs::remove_file(&path) {
			Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
			_ => {}
		}

		let mut target = File::create_new(&path)?;
		// ここから後に失敗しても、書きかけのファイルを残さない。
		let file = Self { path };

		target.write_all(bytes)?;
		Ok(file)
	}

	/// 再生に渡すパス。
	pub fn path(&self) -> Option<&str> {
		self.path.to_str()
	}
}

impl Drop for TemporaryFile {
	/// 消せなくても、OS が一時フォルダーを片付ける。
	fn drop(&mut self) {
		let _ = fs::remove_file(&self.path);
	}
}
