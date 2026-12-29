//! 開発サーバーの接続設定のファイルを読む。
//!
//! 主な機能
//! - `ruvo dev android` がアプリ専用領域に書いた JSON の解釈
//!
//! 接続先は ruvo-dev-client がこの端末自身に限定する。`adb reverse` が端末のポートを
//! 開発マシンへ中継するので、外部のアドレスは必要ない。

use ruvo_dev_client::DevConfig;
use ruvo_platform::msg;
use serde::Deserialize;

/// 設定ファイルの形。
#[derive(Deserialize)]
struct File {
	url: String,
	token: String,
	#[serde(rename = "storageScope")]
	storage_scope: Option<String>,
}

/// `{"url": "ws://127.0.0.1:ポート", "token": "..."}` を読む。失敗したら、表示する説明を返す。
pub fn parse(json: &str) -> Result<DevConfig, String> {
	parse_with_scope(json).map(|(config, _)| config)
}

/// 端末の開発ホストで使うプロジェクト識別値も受け取る。旧 CLI の設定でも起動できる。
pub(crate) fn parse_with_scope(json: &str) -> Result<(DevConfig, Option<String>), String> {
	// serde_json の理由には値が含まれることがあるので、捨てる。
	let file: File =
		serde_json::from_str(json).map_err(|_| msg!("dev.config_android").to_owned())?;
	let config = DevConfig::new(&file.url, &file.token).map_err(|error| error.to_string())?;

	Ok((config, file.storage_scope))
}
