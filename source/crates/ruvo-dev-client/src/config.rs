//! 開発サーバーへの接続情報の読み取りと検証を担当する。
//!
//! 主な機能
//! - 環境変数か引数から、接続先とトークンを受け取る
//! - 接続先をこの端末自身（ループバック）に限定する

use ruvo_protocol::msg;
use std::fmt;

use ruvo_protocol::{DEV_URL_ENV, TOKEN_ENV};

/// 開発サーバーへの接続情報。
///
/// トークンを誤ってログへ出さないよう、Debug は実装しない。
#[derive(Clone, PartialEq, Eq)]
pub struct DevConfig {
	/// `host:port` の形の接続先。
	pub authority: String,
	/// `hello` に載せるトークン。
	pub token: String,
}

/// 接続情報が使えない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
	/// 接続先かトークンが渡されていない。
	Missing,
	/// `ws://host:port` の形ではない。
	InvalidUrl,
	/// ループバック以外を指している。
	NotLocal,
}

impl fmt::Display for ConfigError {
	/// 開発者が次に取る行動の分かる文を書く。
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match self {
			Self::Missing => msg!("dev.server_missing"),
			Self::InvalidUrl => msg!("dev.url_invalid"),
			Self::NotLocal => msg!("dev.not_local"),
		})
	}
}

impl std::error::Error for ConfigError {}

impl DevConfig {
	/// 接続先のURLとトークンから作る。
	pub fn new(url: &str, token: &str) -> Result<Self, ConfigError> {
		if url.is_empty() || token.is_empty() {
			return Err(ConfigError::Missing);
		}

		Ok(Self {
			authority: local_authority(url)?.to_owned(),
			token: token.to_owned(),
		})
	}

	/// CLIが渡す環境変数から作る。
	pub fn from_env() -> Result<Self, ConfigError> {
		let value = |name| std::env::var(name).unwrap_or_default();

		Self::new(&value(DEV_URL_ENV), &value(TOKEN_ENV))
	}
}

/// URL から `host:port` を取り出す。ループバック以外は拒否する。
fn local_authority(url: &str) -> Result<&str, ConfigError> {
	let rest = url.strip_prefix("ws://").ok_or(ConfigError::InvalidUrl)?;
	let authority = rest.strip_suffix('/').unwrap_or(rest);
	let (host, port) = authority.rsplit_once(':').ok_or(ConfigError::InvalidUrl)?;

	if !port.parse::<u16>().is_ok_and(|port| port != 0) {
		return Err(ConfigError::InvalidUrl);
	}

	match host {
		"127.0.0.1" | "localhost" | "[::1]" => Ok(authority),
		_ => Err(ConfigError::NotLocal),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 指定した接続先で読み取った結果を返す。
	fn read(url: &str) -> Result<String, ConfigError> {
		DevConfig::new(url, "t").map(|config| config.authority)
	}

	/// CLI が渡す形を受け付ける。
	#[test]
	fn accepts_loopback() {
		assert_eq!(read("ws://127.0.0.1:4000").as_deref(), Ok("127.0.0.1:4000"));
		assert_eq!(read("ws://[::1]:4000/").as_deref(), Ok("[::1]:4000"));
	}

	/// 外部の接続先や、ループバックに見せかけた名前を拒否する。
	#[test]
	fn rejects_other_targets() {
		assert_eq!(read("ws://example.com:80"), Err(ConfigError::NotLocal));
		assert_eq!(
			read("ws://127.0.0.1.example.com:80"),
			Err(ConfigError::NotLocal)
		);
		assert_eq!(
			read("ws://127.0.0.1:80@example.com:80"),
			Err(ConfigError::NotLocal)
		);
		assert_eq!(read("http://127.0.0.1:80"), Err(ConfigError::InvalidUrl));
		assert_eq!(read("ws://127.0.0.1"), Err(ConfigError::InvalidUrl));
		assert_eq!(read("ws://127.0.0.1:80/path"), Err(ConfigError::InvalidUrl));
	}

	/// 接続先かトークンがない場合は、直接起動されたと判断できる。
	#[test]
	fn reports_missing() {
		assert_eq!(read(""), Err(ConfigError::Missing));
		let missing = DevConfig::new("ws://127.0.0.1:1", "").err();

		assert_eq!(missing, Some(ConfigError::Missing));
	}
}
