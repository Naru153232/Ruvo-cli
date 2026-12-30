//! `ruvo dev`(サーバー)と実行中のEngine(クライアント)の間で送るメッセージ。
//!
//! ブラウザとモバイルのアプリは接続を待ち受けられないため、CLIがWebSocketサーバーになり、
//! Engineが接続する。複数のEngineが同時に接続できる。1つのテキストフレームに1つのJSONを入れ、
//! `type` で種類を区別する。
//!
//! 1. ホストは起動時に接続先とトークンを受け取る。デスクトップは環境変数 [`DEV_URL_ENV`] と
//!    [`TOKEN_ENV`] を使う。
//! 2. Engineは接続して [`EngineMessage::Hello`] を送る。トークンかバージョンが違えば、
//!    サーバーは切断する。
//! 3. サーバーは [`ServerMessage::Update`] を送る。接続と再接続の直後は全件、以後は変更分だけ。
//!    Engineは1件ごとに [`EngineMessage::Applied`] か [`EngineMessage::Error`] を返す。
//!
//! `rev` のないエラーは、イベント処理中の例外など、更新が原因ではないものを表す。
//! [`EngineMessage::Log`] は開発中の記録で、返事は要らない。同梱版は接続を持たないので送らない。

pub mod message;

use std::fmt;

use serde::{Deserialize, Serialize};

/// `hello` で送るバージョン。互換性のない変更をしたら上げる。
pub const PROTOCOL_VERSION: u32 = 1;

/// 開発サーバーのURLを、デスクトップのホストに渡す環境変数。
pub const DEV_URL_ENV: &str = "RUVO_DEV_URL";

/// 開発サーバーのトークンを、デスクトップのホストに渡す環境変数。
pub const TOKEN_ENV: &str = "RUVO_TOKEN";

/// アプリの C++ のコードを入れた共有ライブラリ。CLI が作り、実行ファイルの隣に置く。
pub const NATIVE_LIBRARY: &str = if cfg!(windows) {
	"ruvo_app_native.dll"
} else {
	"libruvo_app_native.so"
};

/// 同じ開発ホストを使うプロジェクトを区別する値。実際のパスは端末へ送らない。
pub const STORAGE_SCOPE_ENV: &str = "RUVO_STORAGE_SCOPE";

/// iOS シミュレーターのホストが、埋め込みの権限を書き換えられるように固定する長さ。
pub const SIMULATOR_ENTITLEMENTS_LENGTH: usize = 1024;

/// iOS シミュレーターのホストに埋め込む権限。キーチェーンはアプリの識別子がないと使えない。
///
/// CLI は同梱版を作るとき、実行ファイルの中のこの並びを同じ長さのまま置き換える。
/// 識別子が長すぎて固定の長さに収まらなければ `None`。
pub fn simulator_entitlements(identifier: &str) -> Option<Vec<u8>> {
	let mut plist = format!(
		"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
		 <key>application-identifier</key><string>{identifier}</string></dict></plist>\n"
	)
	.into_bytes();

	if plist.len() > SIMULATOR_ENTITLEMENTS_LENGTH {
		return None;
	}

	// 閉じタグの後の空白は、plist の内容を変えない。
	plist.resize(SIMULATOR_ENTITLEMENTS_LENGTH, b' ');
	Some(plist)
}

/// アセットを `import` した値の先頭に付く文字。例: `ruvo-asset:src/logo.png`。
pub const ASSET_PREFIX: &str = "ruvo-asset:";

/// CLIが送るメッセージ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ServerMessage {
	Update(Update),
	/// 直前の正常な画面を維持したまま開発用の説明を重ねる。None は説明を消す。
	Diagnostic {
		message: Option<String>,
	},
}

/// 配布アプリの読み取り専用データ。実行コードや開発用接続先を受け付けない。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resources {
	/// 設定の `allowHttp`。暗号化しない通信を許す。
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub allow_http: bool,
	pub styles: Vec<Style>,
	pub assets: Vec<Asset>,
}

/// 同梱ファイルの先頭に置く、素材の名前と長さ。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackedAsset {
	id: String,
	size: usize,
}

/// 同梱ファイルの1行目のJSON。改行の後ろに、素材の中身が同じ順で続く。
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackedHeader {
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	allow_http: bool,
	styles: Vec<Style>,
	assets: Vec<PackedAsset>,
}

impl Resources {
	/// ネイティブの配布版に入れる形にする。Base64にしないので、素材は元の大きさのままになる。
	pub fn pack(self) -> serde_json::Result<Vec<u8>> {
		let assets = self.assets.iter().map(|asset| PackedAsset {
			id: asset.id.clone(),
			size: asset.data.len(),
		});
		let mut data = serde_json::to_vec(&PackedHeader {
			allow_http: self.allow_http,
			assets: assets.collect(),
			styles: self.styles,
		})?;

		// JSONの文字列の中の改行は `\n` と書かれるので、最初の改行が必ず区切りになる。
		data.push(b'\n');

		for asset in self.assets {
			data.extend_from_slice(&asset.data);
		}

		Ok(data)
	}

	/// [`Self::pack`] の結果を読む。長さが合わなければ、途中までの素材も使わない。
	pub fn unpack(data: &[u8]) -> Result<Self, String> {
		let end = data
			.iter()
			.position(|byte| *byte == b'\n')
			.ok_or("Missing separator")?;
		let header: PackedHeader =
			serde_json::from_slice(&data[..end]).map_err(|error| error.to_string())?;
		let mut rest = &data[end + 1..];
		let mut assets = Vec::with_capacity(header.assets.len());

		for PackedAsset { id, size } in header.assets {
			let Some((content, next)) = rest.split_at_checked(size) else {
				return Err(format!("Ended in the middle of {id}"));
			};

			assets.push(Asset {
				id,
				data: content.to_vec(),
			});
			rest = next;
		}

		if !rest.is_empty() {
			return Err("There is extra data".to_owned());
		}

		Ok(Self {
			allow_http: header.allow_http,
			styles: header.styles,
			assets,
		})
	}
}

/// 変更されたファイルの集まり。idはプロジェクトルートからのPOSIX形式の相対パス。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Update {
	/// 更新ごとに増え、Engineの返事に同じ値が入る。
	pub rev: u64,
	/// スクリプト更新時に既存の state を引き継がずアプリを再評価する。
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub reset_state: bool,
	/// 設定の `allowHttp`。暗号化しない通信を許す。更新のたびに今の値を送る。
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub allow_http: bool,
	/// アプリを開始するモジュールのid。
	pub entry: String,
	#[serde(default)]
	pub modules: Vec<Module>,
	/// 空でなければ、すべてのスタイルを優先順位の低い順に並べたもの。変わっていないものも含む。
	/// 空の差分なら、`removed` のもの以外は前のままにする。全件送信では空も有効。
	#[serde(default)]
	pub styles: Vec<Style>,
	/// 素材を全件送るときだけ true。エントリも含む場合はモジュールと CSS も全件。
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub full_assets: bool,
	/// `import` された画像とフォント。
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub assets: Vec<Asset>,
	/// なくなったモジュール、スタイル、アセットのid。
	#[serde(default)]
	pub removed: Vec<String>,
}

impl Update {
	/// 接続・再接続と再コンパイルでは必ずエントリを送る。素材だけの再送は区別する。
	pub fn is_snapshot(&self) -> bool {
		self.full_assets && self.modules.iter().any(|module| module.id == self.entry)
	}
}

/// 変換済みのモジュール。`code` は `__import` と `__export` を使う関数の本体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Module {
	pub id: String,
	pub code: String,
	/// ソースマップ(バージョン3)のJSON文字列。
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub map: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Style {
	pub id: String,
	pub css: String,
}

/// 画像やフォントのファイル。`import` した値は [`ASSET_PREFIX`] の後にidを付けた文字列になる。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset {
	pub id: String,
	/// ファイルの中身。JSONではBase64の文字列にする。
	#[serde(with = "base64_data")]
	pub data: Vec<u8>,
}

/// バイト列と、Base64(標準の文字、`=` 埋めあり)の文字列を変換する。
mod base64_data {
	use base64::{Engine, prelude::BASE64_STANDARD};
	use serde::{Deserialize, Deserializer, Serializer, de::Error};

	/// 文字列にする。
	pub fn serialize<S: Serializer>(data: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
		serializer.serialize_str(&BASE64_STANDARD.encode(data))
	}

	/// 文字列から戻す。
	pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
		let text = String::deserialize(deserializer)?;

		BASE64_STANDARD.decode(text).map_err(D::Error::custom)
	}
}

/// Engineが送るメッセージ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum EngineMessage {
	Hello {
		protocol: u32,
		token: String,
		/// `ruvo dev <名前>` で使う名前。例: `macos`、`ios`。
		platform: String,
	},
	Applied {
		rev: u64,
		ms: f64,
	},
	/// 更新を含むフレームを描画先に渡したことを通知する。物理画面の走査完了は待たない。
	Presented {
		rev: u64,
	},
	Error(EngineError),
	/// アプリとEngineの記録。端末ごとのログを、CLIが1つのターミナルに集める。
	Log {
		level: LogLevel,
		message: String,
	},
	/// エラーの表示で「再読み込み」が押された。CLI は全件を送り直す。
	Reload,
}

/// 記録の重要度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
	Debug,
	Info,
	Warn,
	Error,
}

impl LogLevel {
	/// 表示に使う名前を返す。
	pub fn name(self) -> &'static str {
		match self {
			Self::Debug => "debug",
			Self::Info => "info",
			Self::Warn => "warn",
			Self::Error => "error",
		}
	}
}

/// Engineで起きたエラー。行と列は1から数える。モジュールにソースマップがあれば、
/// 元のソースの位置を表す。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EngineError {
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub rev: Option<u64>,
	pub message: String,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub module: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub line: Option<u32>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub column: Option<u32>,
	/// 例外が起きるまでの呼び出し。内側から順に並ぶ。上の位置しか分からなければ空にする。
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub stack: Vec<StackFrame>,
}

/// 呼び出し1つ分の位置。行と列は1から数える。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackFrame {
	/// 関数の名前。名前のない関数にはない。
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub function: Option<String>,
	pub module: String,
	pub line: u32,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub column: Option<u32>,
}

impl fmt::Display for StackFrame {
	/// `関数 (ファイル:行:列)` の形で書く。
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		let place = place(Some(&self.module), Some(self.line), self.column);

		match &self.function {
			Some(function) => write!(formatter, "{function} ({place})"),
			None => formatter.write_str(&place),
		}
	}
}

/// 分かっている範囲で `ファイル:行:列` にする。ファイルが分からなければ空にする。
fn place(module: Option<&str>, line: Option<u32>, column: Option<u32>) -> String {
	match (module, line, column) {
		(Some(module), Some(line), Some(column)) => format!("{module}:{line}:{column}"),
		(Some(module), Some(line), None) => format!("{module}:{line}"),
		(Some(module), None, _) => module.to_owned(),
		(None, ..) => String::new(),
	}
}

impl ServerMessage {
	/// JSONから読み取る。
	pub fn from_json(json: &str) -> serde_json::Result<Self> {
		serde_json::from_str(json)
	}

	/// JSONにする。
	pub fn to_json(&self) -> String {
		serde_json::to_string(self).expect("文字列と数値だけなので失敗しない")
	}
}

impl EngineMessage {
	/// 画面に重ねる診断と、診断を消す更新の成功を取り出す。描画通知は診断を消さない。
	pub fn update_result(&self) -> Option<Result<(), String>> {
		match self {
			Self::Applied { .. } => Some(Ok(())),
			Self::Error(error) => Some(Err(error.describe())),
			_ => None,
		}
	}

	/// 次に画面へ出す診断を更新する。1回の処理で例外が続いたときは、原因に近い最初のものを残す。
	pub fn update_diagnostic(&self, pending: &mut Option<Result<(), String>>) {
		let Some(result) = self.update_result() else {
			return;
		};

		if result.is_ok() || !matches!(pending, Some(Err(_))) {
			*pending = Some(result);
		}
	}

	/// 現在のバージョンで接続開始のメッセージを作る。
	pub fn hello(token: impl Into<String>, platform: impl Into<String>) -> Self {
		Self::Hello {
			protocol: PROTOCOL_VERSION,
			token: token.into(),
			platform: platform.into(),
		}
	}

	/// JSONから読み取る。
	pub fn from_json(json: &str) -> serde_json::Result<Self> {
		serde_json::from_str(json)
	}

	/// JSONにする。
	pub fn to_json(&self) -> String {
		serde_json::to_string(self).expect("文字列と数値だけなので失敗しない")
	}
}

impl EngineError {
	/// 位置のないエラーを作る。
	pub fn new(message: impl Into<String>) -> Self {
		Self {
			message: message.into(),
			..Self::default()
		}
	}

	/// 起きた位置を `ファイル:行:列` で返す。分からなければ空文字列を返す。
	pub fn place(&self) -> String {
		place(self.module.as_deref(), self.line, self.column)
	}

	/// 呼び出しの一覧を、1行に1つずつ書く。なければ空文字列を返す。
	pub fn stack_text(&self) -> String {
		let mut text = String::new();

		for frame in &self.stack {
			text.push_str(&format!("\n    at {frame}"));
		}

		text
	}

	/// 画面に出す文にする。位置、説明、呼び出しの順に並べる。
	pub fn describe(&self) -> String {
		let place = self.place();
		let separator = if place.is_empty() { "" } else { "\n" };

		format!("{place}{separator}{}{}", self.message, self.stack_text())
	}
}
