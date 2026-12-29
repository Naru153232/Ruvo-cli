//! 外部の道具の実行を担当する。

use std::process::Command;

use crate::PackageError;

/// 実行し、失敗したら出力をエラーに含めて返す。
pub fn run(name: &str, command: &mut Command) -> Result<(), PackageError> {
	let output = command.output().map_err(|error| PackageError::Tool {
		name: name.to_owned(),
		output: format!("Cannot run: {error}"),
	})?;

	if output.status.success() {
		return Ok(());
	}

	// javac は標準エラー出力に、aapt2 と keytool は標準出力に理由を書くことがある。
	let text = [output.stdout, output.stderr].concat();

	Err(PackageError::Tool {
		name: name.to_owned(),
		output: String::from_utf8_lossy(&text).trim().to_owned(),
	})
}
