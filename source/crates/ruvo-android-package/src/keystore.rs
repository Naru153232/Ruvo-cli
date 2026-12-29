//! 開発用の署名鍵の用意を担当する。
//!
//! Android Studio と同じ場所と合言葉を使う。鍵が変わると上書きインストールできなくなるため、
//! 一度作ったものを使い続ける。配布用の署名には使わない。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, process};

use crate::{PackageError, tool};

/// Android の開発用の鍵で共通の、公開されている合言葉。
pub const PASSWORD: &str = "android";

/// 開発用の鍵の名前。
pub const ALIAS: &str = "androiddebugkey";

/// 鍵の場所を返す。なければ作る。
pub fn ensure(keytool: &Path) -> Result<PathBuf, PackageError> {
	let home =
		env::home_dir().ok_or_else(|| PackageError::missing("the home directory", "Set HOME."))?;
	let folder = env::var_os("ANDROID_USER_HOME").map_or(home.join(".android"), PathBuf::from);
	let path = folder.join("debug.keystore");

	if path.exists() {
		return Ok(path);
	}

	fs::create_dir_all(&folder).map_err(PackageError::io(&folder))?;
	// 途中で止まっても壊れた鍵が残らないよう、別名で作ってから移す。
	let partial = folder.join(format!("debug.keystore.{}", process::id()));

	tool::run(
		"keytool",
		Command::new(keytool)
			.args(["-genkeypair", "-storetype", "PKCS12", "-keyalg", "RSA"])
			.args(["-keysize", "2048", "-validity", "10950", "-alias", ALIAS])
			.args(["-storepass", PASSWORD, "-keypass", PASSWORD])
			.args(["-dname", "CN=Android Debug,O=Android,C=US", "-keystore"])
			.arg(&partial),
	)?;
	fs::rename(&partial, &path).map_err(PackageError::io(&path))?;
	Ok(path)
}
