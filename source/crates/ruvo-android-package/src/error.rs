//! APK の作成で起きるエラーを定義する。

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// APK を作れない理由。
#[derive(Debug)]
pub enum PackageError {
	/// 必要な道具がない。
	Missing {
		what: &'static str,
		/// 開発者が次に取る行動。
		help: String,
	},
	/// 道具が失敗した。
	Tool { name: String, output: String },
	/// ファイルを読み書きできない。
	Io { path: PathBuf, source: io::Error },
	/// 共有ライブラリが使えない。
	Library { path: PathBuf, reason: String },
}

impl PackageError {
	/// 足りない道具のエラーを作る。
	pub(crate) fn missing(what: &'static str, help: impl Into<String>) -> Self {
		Self::Missing {
			what,
			help: help.into(),
		}
	}

	/// ファイルのエラーに場所を付ける関数を返す。`map_err` に渡して使う。
	pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
		let path = path.to_owned();

		move |source| Self::Io { path, source }
	}
}

impl fmt::Display for PackageError {
	/// 内容と、分かる場合は解決方法を書く。
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Missing { what, help } => write!(f, "Could not find {what}. {help}"),
			Self::Tool { name, output } => write!(f, "{name} failed:\n{output}"),
			Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
			Self::Library { path, reason } => write!(f, "{}: {reason}", path.display()),
		}
	}
}

impl std::error::Error for PackageError {
	/// 元になった入出力のエラーを返す。
	fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
		match self {
			Self::Io { source, .. } => Some(source),
			_ => None,
		}
	}
}
