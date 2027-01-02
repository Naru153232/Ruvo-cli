//! compiler が返す型と診断。

use ruvo_protocol::{Asset, Module, Style, Update};
use serde::{Deserialize, Serialize};
use std::fmt;

/// 同梱する SDK が必要とするオプション。各ホストが対応する機能だけをビルドする。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NativeFeatures {
	pub storage: bool,
	pub files: bool,
	pub haptics: bool,
	pub notifications: bool,
	pub camera: bool,
	/// アプリ側の設定と合わせて必要な場合だけホストに組み込む。
	pub location: bool,
	/// 通信を行う実装を使うか。
	pub network: bool,
	/// WebSocket の接続を使うか。
	pub websocket: bool,
	/// OS の鍵の保管場所を使うか。
	pub secrets: bool,
	pub biometrics: bool,
	pub share: bool,
	/// 利用者が選ぶファイルの画面を使うか。
	pub picker: bool,
	/// クリップボードの読み取りや画像を扱うか。
	pub clipboard: bool,
	/// 音声の再生を使うか。
	pub audio: bool,
	/// 動画の再生と、描画面の上に重ねる表示を使うか。
	pub video: bool,
	/// SVG の素材を含むか。Engine は拡張子で SVG と判断する。
	pub svg: bool,
	/// 次の4つは、その形式の画像を素材に含むか。展開を OS に任せるホストは使わない。
	pub png: bool,
	pub jpeg: bool,
	pub gif: bool,
	pub webp: bool,
	/// 設定にウィジェットがある場合だけホストに組み込む。
	pub widgets: bool,
	/// iOS の OS 固有の機能のうち、アプリが使うもの。
	pub native: NativeModules,
}

/// SDK の各モジュールに対応する、iOS の OS 固有の機能。CLI が Swift のファイルと
/// Info.plist の説明を選ぶのに使う。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NativeModules {
	pub contacts: bool,
	pub calendar: bool,
	pub photos: bool,
	pub motion: bool,
	pub live_activities: bool,
	pub purchases: bool,
	pub review: bool,
	pub system: bool,
	pub background: bool,
	pub push: bool,
	/// OS 標準のタブバー。
	pub tab_bar: bool,
	/// OS 標準のツールバー。
	pub toolbar: bool,
	/// ウィジェットのボタン (`ruvo/widget-actions`)。
	pub widget_actions: bool,
	/// ガラスの板。
	/// SF Symbols の絵柄。
	pub symbol: bool,
	/// Dock やツールバーなど、macOS だけの機能。Swift を使わないので [`Self::names`] には含めない。
	pub mac: bool,
	/// Web のページの表示。
	pub web_view: bool,
	/// 地図。
	pub map: bool,
	/// PDF の表示。
	pub pdf: bool,
	/// ファイルのプレビュー。
	pub quick_look: bool,
	/// Apple でサインイン。
	pub apple_sign_in: bool,
	/// アプリ自身が書いたネイティブコード。SDK の機能ではないので [`Self::names`] には含めない。
	pub app: bool,
}

impl NativeFeatures {
	/// `svg` 要素を作るコードがあれば、SVG の処理を有効にする。要素は素材なしでも描けるため。
	/// npm のアイコン部品はタグ名を配列などに持つので、同じ文字列があれば使うとみなす。
	pub(crate) fn mark_code(&mut self, code: &str) {
		// メニューのアイコンは実行時に SVG の文字列を組み立てることもある。
		self.svg |= ["<svg", "\"svg\"", "'svg'", "`svg`"]
			.iter()
			.any(|tag| code.contains(tag));
	}

	/// 素材の表示に必要な機能を有効にする。ホストが読めるのは、ここに含まれる素材だけ。
	pub(crate) fn mark_asset(&mut self, asset: &Asset) {
		let data = &asset.data;

		self.svg |= std::path::Path::new(&asset.id)
			.extension()
			.is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
		// 画像の形式は、ホストと同じように中身の先頭で見分ける。
		self.png |= data.starts_with(b"\x89PNG\r\n\x1a\n");
		self.jpeg |= data.starts_with(&[0xff, 0xd8, 0xff]);
		self.gif |= data.starts_with(b"GIF8");
		self.webp |= data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP");
	}
}

impl NativeModules {
	/// SDK のモジュール名と、ホストの機能名の対応。
	pub const SDK: [(&'static str, &'static str); 19] = [
		("ruvo/contacts", "contacts"),
		("ruvo/calendar", "calendar"),
		("ruvo/photos", "photos"),
		("ruvo/motion", "motion"),
		("ruvo/live-activities", "liveActivities"),
		("ruvo/purchases", "purchases"),
		("ruvo/app-review", "review"),
		("ruvo/system", "system"),
		("ruvo/background-tasks", "background"),
		("ruvo/push", "push"),
		("ruvo/native-tabs", "tabBar"),
		("ruvo/symbol-view", "symbol"),
		("ruvo/web-view", "webView"),
		("ruvo/map", "map"),
		("ruvo/pdf-view", "pdf"),
		("ruvo/preview", "quickLook"),
		("ruvo/apple-sign-in", "appleSignIn"),
		("ruvo/toolbar", "toolbar"),
		("ruvo/widget-actions", "widgetActions"),
	];

	/// SDK のモジュールを使うなら、その機能を有効にする。
	pub fn mark(&mut self, module: &str) {
		self.mac |= module == "ruvo/mac-os";

		// `BottomTab` と `BottomTabs` も、iOS では OS のタブバーを使う。
		let module = match module {
			"ruvo/bottom-tab" | "ruvo/bottom-tabs" => "ruvo/native-tabs",
			other => other,
		};

		let Some((_, name)) = Self::SDK.iter().find(|(id, _)| *id == module) else {
			return;
		};

		*self.flag(name) = true;
	}

	fn flag(&mut self, name: &str) -> &mut bool {
		match name {
			"contacts" => &mut self.contacts,
			"calendar" => &mut self.calendar,
			"photos" => &mut self.photos,
			"motion" => &mut self.motion,
			"liveActivities" => &mut self.live_activities,
			"purchases" => &mut self.purchases,
			"review" => &mut self.review,
			"system" => &mut self.system,
			"background" => &mut self.background,
			"tabBar" => &mut self.tab_bar,
			"toolbar" => &mut self.toolbar,
			"symbol" => &mut self.symbol,
			"webView" => &mut self.web_view,
			"map" => &mut self.map,
			"pdf" => &mut self.pdf,
			"quickLook" => &mut self.quick_look,
			"appleSignIn" => &mut self.apple_sign_in,
			"widgetActions" => &mut self.widget_actions,
			_ => &mut self.push,
		}
	}

	/// 有効な機能の名前。Swift のファイルの選択に使う。
	pub fn names(self) -> Vec<&'static str> {
		let flags = [
			self.contacts,
			self.calendar,
			self.photos,
			self.motion,
			self.live_activities,
			self.purchases,
			self.review,
			self.system,
			self.background,
			self.push,
			self.tab_bar,
			self.symbol,
			self.web_view,
			self.map,
			self.pdf,
			self.quick_look,
			self.apple_sign_in,
			self.toolbar,
			self.widget_actions,
		];

		Self::SDK
			.iter()
			.zip(flags)
			.filter(|(_, used)| *used)
			.map(|((_, name), _)| *name)
			.collect()
	}

	/// 一つでも使うか。
	pub fn any(self) -> bool {
		self != Self::default()
	}
}

/// 配布用 JS と、そのコードから判定したネイティブ機能。
pub struct AppBundle {
	pub code: String,
	pub features: NativeFeatures,
	/// 静的な経路がなく、import() を経由したときだけ評価する ID。解析できない場合は None。
	pub lazy_modules: Option<Vec<String>>,
	/// 頼まれたときだけ作る、元のファイルと行への対応表。配布物には入れない。
	pub map: Option<String>,
}

/// ruvo-protocol の `update` から `rev` を除いたもの。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateSet {
	pub entry: String,
	pub modules: Vec<Module>,
	pub styles: Vec<Style>,
	pub assets: Vec<Asset>,
	pub removed: Vec<String>,
	/// 設定の `allowHttp`。暗号化しない通信を許す。
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub allow_http: bool,
	/// `<WidgetElement>` で定義したウィジェットの全件。配布版を作る CLI だけが使い、Engine には送らない。
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub widgets: Vec<crate::WidgetDefinition>,
}

impl UpdateSet {
	/// Engine に送るものがなければ true。
	pub fn is_empty(&self) -> bool {
		self.modules.is_empty()
			&& self.styles.is_empty()
			&& self.assets.is_empty()
			&& self.removed.is_empty()
	}

	/// `rev` を付けて protocol の update にする。
	pub fn into_update(self, rev: u64) -> Update {
		Update {
			rev,
			reset_state: false,
			full_assets: false,
			allow_http: self.allow_http,
			entry: self.entry,
			modules: self.modules,
			styles: self.styles,
			assets: self.assets,
			removed: self.removed,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
	/// プロジェクトルートからの POSIX 相対パス。
	pub file: String,
	pub message: String,
	/// 1 始まり。
	pub line: Option<u32>,
	/// 1 始まり。文字数で数える。
	pub column: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostics(pub Vec<Diagnostic>);

impl fmt::Display for Diagnostics {
	/// 診断を `file:line:column: message` の行にする。
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		for (i, d) in self.0.iter().enumerate() {
			if i > 0 {
				writeln!(f)?;
			}

			write!(f, "{}", d.file)?;

			if let (Some(l), Some(c)) = (d.line, d.column) {
				write!(f, ":{l}:{c}")?;
			}

			write!(f, ": {}", d.message)?;
		}

		Ok(())
	}
}

impl std::error::Error for Diagnostics {}
