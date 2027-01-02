//! プロジェクト設定の既定値、型検査とホスト別の制約をまとめる。

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use ruvo_compiler::{CONFIG_FILE, MAX_CONFIG_BYTES, parse_config};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::cache::Optimization;
use crate::platform::{Platform, host_platform};

mod migration;
pub(crate) use migration::{migrate, migrate_at_start};

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct IosPackage {
	pub widget_bundle_id: Option<String>,
	pub resources: Vec<String>,
	pub shared_user_defaults: bool,
	pub app_attest: bool,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
	#[serde(skip)]
	pub ios: IosPackage,
	pub name: String,
	pub version: String,
	pub app_id: Option<String>,
	/// プロジェクトからの相対パスで指定する、正方形の PNG。
	pub icon: Option<String>,
	/// 最初に実行するファイル。プロジェクトからの相対パス。
	pub entry: Option<String>,
	/// アプリ内から切り替える別のアイコン。名前と PNG の場所。iOS と Android だけで使う。
	pub alternate_icons: std::collections::BTreeMap<String, String>,
	pub splash: Option<SplashScreen>,
	pub platforms: Option<Vec<Platform>>,
	pub permissions: Permissions,
	/// ストアに送る版の通し番号。提出のたびに増やす。省略時は 1。
	pub build_number: Option<u32>,
	/// `--release` の署名に使う鍵の場所と名前。合言葉は書かず、環境変数で渡す。
	pub signing: Signing,
	/// 同梱版を開けるリンクの接頭辞。OS に登録する。
	pub links: Vec<String>,
	/// アプリに入れてよい公開設定の名前。値は `.env` と環境変数から読む。
	pub public_env: Vec<String>,
	/// 既存アプリ向けに、接頭辞のない名前を個別に許可する。省略時は空。
	pub secret_env: Vec<String>,
	/// 暗号化しない `http://` と `ws://` の通信を許す。
	pub allow_http: bool,
	/// 配布用の外部画像の取得・展開。省略時はコンパイラが画像の参照から判断する。
	pub remote_images: Option<bool>,
	pub widgets: Vec<Widget>,
	/// iOS と macOS の Info.plist に足す項目。Swift のコードが使う機能の利用目的などを書く。
	pub info_plist: serde_json::Map<String, serde_json::Value>,
	/// アプリのネイティブコードだけが使う外部ライブラリ。
	pub dependencies: Dependencies,
	pub development: Development,
	pub build: Build,
	/// `android.usesPermissions`。マニフェストに足す権限の名前。
	#[serde(skip)]
	pub uses_permissions: Vec<String>,
	/// `android.orientation`。省略時は端末の向きに従う。
	#[serde(skip)]
	pub orientation: Option<Orientation>,
	/// `android.metaData`。外部のサービスの鍵の ID などをマニフェストに書く。
	#[serde(skip)]
	pub meta_data: std::collections::BTreeMap<String, String>,
	/// `web` の欄の、ページの指定。
	#[serde(skip)]
	pub web: WebPage,
}

/// `entry` を指定しないアプリの、最初に実行するファイル。
pub const DEFAULT_ENTRY: &str = "src/App.tsx";

/// 画面の向きの固定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
	Portrait,
	Landscape,
}

/// 配布する Web ページの指定。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct WebPage {
	/// アプリを置く URL のパス。省略時は `/`。
	pub base: Option<String>,
	pub lang: Option<String>,
	pub description: Option<String>,
	pub theme_color: Option<String>,
}

/// OS ごとの欄の名前。
const SECTIONS: [(Platform, &str); 6] = [
	(Platform::Ios, "ios"),
	(Platform::Android, "android"),
	(Platform::Macos, "macos"),
	(Platform::Windows, "windows"),
	(Platform::Web, "web"),
	(Platform::Linux, "linux"),
];

/// 書いたアプリだけが取得する外部ライブラリ。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dependencies {
	/// Maven の座標。`グループ:名前:版`。
	pub android: Vec<String>,
	/// NuGet のパッケージ名と版。
	pub windows: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Development {
	pub hot_reload: bool,
	pub preserve_state: bool,
	pub open_browser: bool,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Build {
	pub optimize: Optimization,
	pub tree_shaking: bool,
	pub minify: bool,
}

/// ホーム画面などに置くウィジェット。中身はアプリが実行中に送る。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
	/// WidgetKit でサイズをまとめる識別子。
	pub kind: Option<String>,
	/// アプリのコードで指定する名前。
	pub name: String,
	/// OS の追加画面で利用者に見せる名前。
	pub title: String,
	#[serde(default)]
	pub size: WidgetSize,
}

impl Widget {
	/// 指定のない場合は従来の登録名を保つ。
	pub fn kind(&self) -> &str {
		self.kind.as_deref().unwrap_or(&self.name)
	}
}

/// 置いたときの最初の大きさ。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetSize {
	#[default]
	Small,
	Medium,
	Large,
}

/// 起動画面の指定。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct SplashScreen {
	pub image: Option<String>,
	pub background_color: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
	/// 省略しても、位置の SDK を import すれば権限を書く。
	location: Option<LocationScope>,
	/// 許可の画面に出す説明を置き換える。
	pub messages: Messages,
}

/// 配布用の署名の指定。同じ内容の環境変数があれば、そちらを優先する。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Signing {
	pub android: AndroidSigning,
	pub ios: IosSigning,
	pub macos: MacosSigning,
	pub windows: WindowsSigning,
}

/// macOS の配布用の証明書。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MacosSigning {
	/// キーチェーンにある証明書の名前。
	pub identity: Option<String>,
}

/// Windows の署名に使う証明書。合言葉が要らないように、証明書ストアから選ぶ。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowsSigning {
	/// 証明書の拇印 (SHA-1 の 16 進 40 桁)。
	pub thumbprint: Option<String>,
}

/// Android のアップロード鍵。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct AndroidSigning {
	pub keystore: Option<String>,
	pub key_alias: Option<String>,
	/// Google Play に送るサービスアカウントの JSON の場所。
	pub service_account: Option<String>,
}

/// iOS の配布用の証明書と、プロビジョニングプロファイル。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct IosSigning {
	/// キーチェーンにある証明書の名前。
	pub identity: Option<String>,
	pub provisioning_profile: Option<String>,
	/// ウィジェットとライブアクティビティの拡張機能向け。
	pub widget_provisioning_profile: Option<String>,
	/// 自動署名で使う Apple Developer のアカウントのメールアドレス。
	pub apple_id: Option<String>,
	/// 自動署名で使うチーム ID。
	pub team_id: Option<String>,
	/// App Store Connect の API キー (.p8) の場所。
	pub api_key: Option<String>,
	pub api_key_id: Option<String>,
	pub api_issuer_id: Option<String>,
}

/// Apple の利用目的の説明。省略した項目は既定の文を使う。
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Messages {
	pub camera: Option<String>,
	pub location: Option<String>,
	pub face_id: Option<String>,
	pub contacts: Option<String>,
	pub calendar: Option<String>,
	pub reminders: Option<String>,
	pub photos: Option<String>,
	pub photos_add: Option<String>,
	pub motion: Option<String>,
}

impl Messages {
	/// 指定された文をすべて返す。
	fn specified(&self) -> impl Iterator<Item = &String> {
		[
			&self.camera,
			&self.location,
			&self.face_id,
			&self.contacts,
			&self.calendar,
			&self.reminders,
			&self.photos,
			&self.photos_add,
			&self.motion,
		]
		.into_iter()
		.flatten()
	}
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LocationScope {
	Approximate,
}

impl Default for Development {
	/// 保存した変更をすぐに確認できる設定。
	fn default() -> Self {
		Self {
			hot_reload: true,
			preserve_state: true,
			open_browser: true,
		}
	}
}

impl Default for Build {
	/// 既定で未使用のモジュールと JS の余分な空白を取り除く。
	fn default() -> Self {
		Self {
			optimize: Optimization::Balanced,
			tree_shaking: true,
			minify: true,
		}
	}
}

impl Default for Config {
	/// 設定なしでも従来のローカル用識別子と表示名で起動する。
	fn default() -> Self {
		Self {
			name: "Ruvo".to_owned(),
			version: "0.1.0".to_owned(),
			app_id: None,
			icon: None,
			entry: None,
			alternate_icons: Default::default(),
			splash: None,
			platforms: None,
			permissions: Permissions::default(),
			build_number: None,
			signing: Signing::default(),
			links: Vec::new(),
			public_env: Vec::new(),
			secret_env: Vec::new(),
			allow_http: false,
			remote_images: None,
			widgets: Vec::new(),
			ios: Default::default(),
			info_plist: serde_json::Map::new(),
			dependencies: Dependencies::default(),
			development: Development::default(),
			build: Build::default(),
			uses_permissions: Vec::new(),
			web: WebPage::default(),
			orientation: None,
			meta_data: Default::default(),
		}
	}
}

impl Config {
	/// publicEnv と secretEnv に登録した名前。
	pub fn env_names(&self) -> Vec<String> {
		[self.public_env.as_slice(), self.secret_env.as_slice()].concat()
	}

	/// 設定がなければ既定値を使う。読み込み失敗は明示し、外部のリンクをたどらない。
	pub fn load(root: &Path) -> Result<Self> {
		Self::load_for(root, None)
	}

	/// 最初に実行するファイル。コマンドの指定、設定の `entry`、`src/App.tsx` の順に使う。
	pub fn entry_of(root: &Path, given: Option<String>) -> Result<String> {
		if let Some(entry) = given {
			return Ok(entry);
		}

		Ok(Self::load(root)?
			.entry
			.unwrap_or_else(|| DEFAULT_ENTRY.to_owned()))
	}

	/// 対象の欄がある項目は、共通の値より優先する。
	pub fn load_for(root: &Path, platform: Option<Platform>) -> Result<Self> {
		let Some(source) = Self::read_source(root)? else {
			return Ok(Self::default());
		};
		Self::parse_for(&source, platform)
			.with_context(|| format!("Check the settings in {}", root.join(CONFIG_FILE).display()))
	}

	/// 検査と移行のどちらでもリンクをたどらず、読み込む長さを制限する。
	fn read_source(root: &Path) -> Result<Option<String>> {
		let path = root.join(CONFIG_FILE);
		let metadata = match fs::symlink_metadata(&path) {
			Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
			other => other.with_context(|| format!("Cannot check {}", path.display()))?,
		};

		ensure!(metadata.is_file(), "{CONFIG_FILE} must be a regular file");
		let mut source = String::new();

		File::open(&path)?
			.take(MAX_CONFIG_BYTES as u64 + 1)
			.read_to_string(&mut source)
			.with_context(|| format!("Cannot read {} as UTF-8", path.display()))?;
		Ok(Some(source))
	}

	/// 使わない対象の欄の誤りも見逃さないよう、すべて調べてから指定の対象を返す。
	fn parse_for(source: &str, platform: Option<Platform>) -> Result<Self> {
		Self::parse_mode(source, platform, false)
	}

	/// 実機への開発用インストールと配布ビルドを署名の解決前に区別する。
	pub fn load_build(root: &Path, platform: Platform, release: bool) -> Result<Self> {
		if !release || platform != Platform::Ios {
			return Self::load_for(root, Some(platform));
		}
		let Some(source) = Self::read_source(root)? else {
			return Ok(Self::default());
		};
		Self::parse_mode(&source, Some(platform), true)
			.context("Check ios.release in ruvo.config.ts")
	}

	/// 配布設定を通常の iOS 設定に重ねてから共通設定と合わせる。
	fn ios_release(mut value: Value, overrides: &Value) -> Result<Self> {
		let ios = value
			.get_mut("ios")
			.and_then(Value::as_object_mut)
			.context("ios must be an object")?;
		for (key, item) in overrides
			.as_object()
			.context("ios.release must be an object")?
		{
			if matches!(key.as_str(), "infoPlist" | "signing" | "permissions") {
				extend(object(ios, key)?, item.clone(), key)?;
			} else {
				ios.insert(key.clone(), item.clone());
			}
		}
		Self::merged(value, Some(Platform::Ios))
	}

	/// 両方の設定を検査し、選択した設定だけをビルドに渡す。
	fn parse_mode(source: &str, platform: Option<Platform>, release: bool) -> Result<Self> {
		let mut value = parse_config(source)?;
		let overrides = value
			.get_mut("ios")
			.and_then(Value::as_object_mut)
			.and_then(|ios| ios.remove("release"));
		let base = Self::merged(value.clone(), None)?;

		// ID は対象の欄だけに書けるので、共通の値には求めない。
		base.validate(false)?;
		let mut selected = None;

		for (target, section) in SECTIONS {
			let mut config = Self::merged(value.clone(), Some(target))?;

			// リンクと位置情報の登録に ID が要るのは有効な Apple・Android の配布先。
			let require_id = matches!(target, Platform::Ios | Platform::Macos | Platform::Android)
				&& base
					.platforms
					.as_ref()
					.is_none_or(|list| list.contains(&target));
			config
				.validate(require_id)
				.with_context(|| format!("Check the settings for {section}"))?;

			if target == Platform::Ios
				&& let Some(settings) = &overrides
			{
				let distribution =
					Self::ios_release(value.clone(), settings).context("Check ios.release")?;
				distribution
					.validate(require_id)
					.context("Check ios.release")?;
				if release {
					config = distribution;
				}
			}
			if platform == Some(target) {
				config.allow_apple_http(target);
				selected = Some(config);
			}
		}

		Ok(selected.unwrap_or(base))
	}

	/// iOS と macOS は http を既定で止めるので、許すことを Info.plist に書く。
	fn allow_apple_http(&mut self, platform: Platform) {
		if self.allow_http && matches!(platform, Platform::Ios | Platform::Macos) {
			self.info_plist
				.entry("NSAppTransportSecurity")
				.or_insert_with(|| serde_json::json!({}))["NSAllowsArbitraryLoads"] =
				Value::Bool(true);
		}
	}

	/// 対象の欄を共通の項目に重ねる。ほかの対象の欄は使わない。
	fn merged(mut value: Value, platform: Option<Platform>) -> Result<Self> {
		let mut selected = None;

		if let Value::Object(root) = &mut value {
			for (target, name) in SECTIONS {
				if let Some(section) = root.remove(name)
					&& platform == Some(target)
				{
					selected = Some((name, section));
				}
			}
		}

		let mut uses_permissions = Vec::new();
		let mut ios = Map::new();
		let mut web = Map::new();
		let mut orientation = None;
		let mut meta_data = std::collections::BTreeMap::new();

		if let (Some((name, section)), Value::Object(root)) = (selected, &mut value) {
			let Value::Object(section) = section else {
				bail!("{name} must be an object");
			};
			let apple = matches!(name, "ios" | "macos");

			for (key, item) in section {
				match key.as_str() {
					"appId" | "name" | "version" | "icon" | "buildNumber" => {
						root.insert(key, item);
					}
					"splash" | "alternateIcons" if matches!(name, "ios" | "android") => {
						root.insert(key, item);
					}
					"signing" if !matches!(name, "web" | "linux") => {
						overlay(object(root, "signing")?, name, item)?;
					}
					"permissions" if apple => {
						let messages = object(object(root, "permissions")?, "messages")?;

						extend(messages, item, "permissions")?;
					}
					"infoPlist" if apple => extend(object(root, "infoPlist")?, item, "infoPlist")?,
					"widgetBundleId" | "resources" | "sharedUserDefaults" | "appAttest"
						if name == "ios" =>
					{
						ios.insert(key, item);
					}
					"usesPermissions" if name == "android" => {
						uses_permissions = serde_json::from_value(item)?;
					}
					"orientation" if name == "android" => {
						orientation = Some(serde_json::from_value(item)?);
					}
					// iOS は Info.plist の向きの一覧に置き換える。infoPlist に書けばそちらが勝つ。
					"orientation" if name == "ios" => {
						let list = match serde_json::from_value(item)? {
							Orientation::Portrait => vec!["UIInterfaceOrientationPortrait"],
							Orientation::Landscape => vec![
								"UIInterfaceOrientationLandscapeLeft",
								"UIInterfaceOrientationLandscapeRight",
							],
						};
						let plist = object(root, "infoPlist")?;

						for key in [
							"UISupportedInterfaceOrientations",
							"UISupportedInterfaceOrientations~ipad",
						] {
							plist.entry(key).or_insert_with(|| serde_json::json!(list));
						}
					}
					"metaData" if name == "android" => {
						meta_data = serde_json::from_value(item)?;
					}
					"base" | "lang" | "description" | "themeColor" if name == "web" => {
						web.insert(key, item);
					}
					_ => bail!("{name}.{key} is not a setting"),
				}
			}
		}

		let mut config: Self = serde_json::from_value(value)?;

		config.uses_permissions = uses_permissions;
		config.orientation = orientation;
		config.meta_data = meta_data;
		config.ios = serde_json::from_value(Value::Object(ios))?;
		config.web = serde_json::from_value(Value::Object(web))?;
		Ok(config)
	}

	/// CLI と OS の両方が受け取れる名前、版、対象だけを許可する。
	fn validate(&self, require_ids: bool) -> Result<()> {
		let config = self;

		ensure!(
			valid_title(&config.name),
			"name must be 1 to 60 characters, without surrounding spaces or control characters"
		);
		let version = &config.version;

		ensure!(
			version.split('.').count() == 3
				&& version.split('.').all(|part| !part.is_empty()
					&& part.len() <= 9
					&& (part == "0" || !part.starts_with('0'))
					&& part.bytes().all(|c| c.is_ascii_digit())),
			"version must be three integers such as 1.0.0"
		);

		if let Some(id) = &config.app_id {
			ensure!(
				valid_id(id),
				"appId must be dot-separated alphanumerics starting with a letter, such as com.example.myapp, and not the development ID"
			);
		}

		ensure!(
			config.alternate_icons.len() <= 10
				&& config.alternate_icons.keys().all(|name| {
					name.len() <= 40
						&& name.starts_with(|c: char| c.is_ascii_lowercase())
						&& name
							.bytes()
							.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
				}),
			"alternateIcons takes up to 10 names of 1-40 lowercase letters, digits or _, starting with a letter"
		);
		ensure!(
			config.uses_permissions.iter().all(|name| {
				!name.is_empty()
					&& name
						.bytes()
						.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_'))
			}),
			"android.usesPermissions entries must look like android.permission.VIBRATE"
		);
		ensure!(
			config
				.meta_data
				.iter()
				.all(|(name, value)| valid_text(name, 200) && valid_text(value, 1000)),
			"android.metaData needs names and string values without surrounding spaces"
		);
		ensure!(
			[
				&config.web.lang,
				&config.web.description,
				&config.web.theme_color
			]
			.into_iter()
			.flatten()
			.all(|text| valid_text(text, 200)),
			"web settings must be 1 to 200 characters, without surrounding spaces or control characters"
		);

		ensure!(
			config.web.base.as_deref().is_none_or(valid_base),
			"web.base must be \"./\" or a path that starts and ends with /, such as /app/"
		);

		if require_ids && config.permissions.location.is_some() {
			ensure!(
				config
					.app_id
					.as_ref()
					.is_some_and(|id| !id.eq_ignore_ascii_case("dev.ruvo.app.local")),
				"permissions.location requires an appId specific to the app"
			);
		}

		ensure!(
			config
				.build_number
				.is_none_or(|number| (1..=2_100_000_000).contains(&number)),
			"buildNumber must be an integer from 1 to 2100000000"
		);
		ensure!(
			config.permissions.messages.specified().all(|text| {
				text.trim() == text
					&& !text.is_empty()
					&& text.chars().count() <= 200
					&& !text.chars().any(char::is_control)
			}),
			"permissions.messages text must be 1 to 200 characters, without surrounding spaces or control characters"
		);

		if !config.links.is_empty() {
			crate::links::check(&config.links)?;
			// 既定の識別子は複数の試作で共有するため、リンクの宛先が入れ替わってしまう。
			ensure!(
				!require_ids
					|| config
						.app_id
						.as_ref()
						.is_some_and(|id| !id.eq_ignore_ascii_case("dev.ruvo.app.local")),
				"links requires an appId specific to the app"
			);
		}

		for (index, name) in config.public_env.iter().enumerate() {
			ruvo_compiler::check_public_name(name).map_err(anyhow::Error::msg)?;
			ensure!(
				!config.public_env[..index].contains(name),
				"publicEnv lists {name} twice"
			);
		}

		let secret_env = &config.secret_env;

		for (index, name) in secret_env.iter().enumerate() {
			ruvo_compiler::check_secret_name(name).map_err(anyhow::Error::msg)?;
			ensure!(
				!secret_env[..index].contains(name),
				"secretEnv lists {name} twice"
			);
		}

		check_dependencies(&config.dependencies)?;
		if let Some(id) = &config.ios.widget_bundle_id {
			let parent = config
				.app_id
				.as_deref()
				.context("ios.widgetBundleId requires appId")?;
			ensure!(
				id.len() <= 255
					&& id
						.strip_prefix(parent)
						.and_then(|s| s.strip_prefix('.'))
						.is_some_and(|suffix| suffix.split('.').all(|part| !part.is_empty()
							&& part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))),
				"ios.widgetBundleId must be a full extension identifier starting with {parent}."
			);
		}
		check_widgets(&config.widgets)?;
		check_info_plist(&config.info_plist)?;

		if let Some(list) = &config.platforms {
			ensure!(
				!list.is_empty() && list.iter().enumerate().all(|(i, p)| !list[..i].contains(p)),
				"platforms must list at least one target without duplicates"
			);
		}

		Ok(())
	}

	/// 設定ファイルの一覧に、ソースの `<WidgetElement>` を加える。同じ名前は 1 か所だけに書ける。
	pub fn all_widgets(&self, defined: &[ruvo_compiler::WidgetDefinition]) -> Result<Vec<Widget>> {
		let mut widgets = self.widgets.clone();

		widgets.extend(defined.iter().map(|widget| Widget {
			name: widget.name.clone(),
			kind: widget.kind.clone(),
			title: widget.title.clone(),
			// 値は compiler が確かめている。
			size: match widget.size.as_deref() {
				Some("medium") => WidgetSize::Medium,
				Some("large") => WidgetSize::Large,
				_ => WidgetSize::Small,
			},
		}));
		check_widgets(&widgets)?;
		Ok(widgets)
	}

	/// ユーザー指定の識別子は全環境で同一とする。省略時は開発用と区別する。
	pub fn identifier(&self, platform: Platform) -> &str {
		self.app_id
			.as_deref()
			.unwrap_or(if platform == Platform::Macos {
				"dev.ruvo.app.local.macos"
			} else {
				"dev.ruvo.app.local"
			})
	}

	/// 設定で除外された対象のビルドや起動は準備の前に止める。
	pub fn check_platform(&self, platform: Platform) -> Result<()> {
		ensure!(
			self.platforms
				.as_ref()
				.is_none_or(|list| list.contains(&platform)),
			"platforms in {CONFIG_FILE} does not include {}",
			platform.name()
		);
		Ok(())
	}

	/// 引数がなければホストを優先し、対象外なら設定の先頭を使用する。
	pub fn targets(&self, mut requested: Vec<Platform>) -> Result<Vec<Platform>> {
		if requested.is_empty() {
			let host = host_platform();
			let target = self
				.platforms
				.as_deref()
				.filter(|items| !items.contains(&host))
				.and_then(|items| items.first())
				.copied()
				.unwrap_or(host);

			requested.push(target);
		}

		let mut targets = Vec::new();

		for platform in requested {
			self.check_platform(platform)?;

			if !targets.contains(&platform) {
				targets.push(platform);
			}
		}

		Ok(targets)
	}
}

/// 中のオブジェクトを取り出し、なければ作る。
fn object<'a>(map: &'a mut Map<String, Value>, key: &str) -> Result<&'a mut Map<String, Value>> {
	map.entry(key)
		.or_insert_with(|| Value::Object(Map::new()))
		.as_object_mut()
		.with_context(|| format!("{key} must be an object"))
}

/// 欄の項目を、共通の項目に一つずつ重ねる。
fn extend(map: &mut Map<String, Value>, items: Value, key: &str) -> Result<()> {
	let Value::Object(items) = items else {
		bail!("{key} must be an object");
	};

	map.extend(items);
	Ok(())
}

/// `signing` のように、もう一段内側に重ねる。
fn overlay(map: &mut Map<String, Value>, key: &str, items: Value) -> Result<()> {
	extend(object(map, key)?, items, key)
}

/// 前後の空白と制御文字のない、長さの決まった文。
fn valid_text(text: &str, max: usize) -> bool {
	!text.is_empty()
		&& text.trim() == text
		&& text.chars().count() <= max
		&& !text.chars().any(char::is_control)
}

/// 利用者に見せる名前に、前後の空白、制御文字と XML に書けない文字を認めない。
fn valid_title(title: &str) -> bool {
	!title.is_empty()
		&& title.trim() == title
		&& title.chars().count() <= 60
		&& !title
			.chars()
			.any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

/// ウィジェットの名前と題名を確かめる。名前の規則は Engine の widgets.rs と合わせる。
fn check_widgets(widgets: &[Widget]) -> Result<()> {
	for (index, widget) in widgets.iter().enumerate() {
		let name = &widget.name;

		ensure!(
			name.len() <= 40
				&& name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
				&& name
					.bytes()
					.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
			"widgets name must be up to 40 lowercase letters, digits or hyphens, starting with a lowercase letter"
		);
		ensure!(
			!widgets[..index].iter().any(|other| other.name == *name),
			"Duplicate widgets name: {name}"
		);
		let kind = widget.kind();
		ensure!(
			valid_text(kind, 255) && !kind.contains(['\u{fffe}', '\u{ffff}']),
			"Widget kind must be 1 to 255 characters without surrounding spaces or control characters"
		);
		for other in widgets[..index].iter().filter(|other| other.kind() == kind) {
			ensure!(
				other.title == widget.title,
				"Widgets of kind {kind} must use the same title"
			);
			ensure!(
				other.size != widget.size,
				"Duplicate size for widget kind {kind}"
			);
		}
		ensure!(
			valid_title(&widget.title),
			"widgets title must be 1 to 60 characters, without surrounding spaces or control characters"
		);
	}

	Ok(())
}

/// 名前と版はビルドの設定と引数になるので、使える文字を限る。
fn check_dependencies(list: &Dependencies) -> Result<()> {
	let plain = |text: &str| {
		!text.is_empty()
			&& !text.starts_with('-')
			&& text
				.chars()
				.all(|letter| letter.is_ascii_alphanumeric() || "._-+".contains(letter))
	};

	ensure!(
		list.android
			.iter()
			.all(|name| name.split(':').count() == 3 && name.split(':').all(plain)),
		"dependencies.android entries must look like com.example:library:1.0.0"
	);
	ensure!(
		list.windows
			.iter()
			.all(|(name, version)| plain(name) && plain(version)),
		"dependencies.windows entries need a package name and a version"
	);
	Ok(())
}

/// plist に変換できる文字列、数値、真偽値、配列、辞書だけを許す。
fn plist_value(value: &Value) -> bool {
	let text = |s: &str| {
		!s.trim().is_empty()
			&& s.chars()
				.all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
	};
	match value {
		Value::String(s) => text(s),
		Value::Bool(_) | Value::Number(_) => true,
		Value::Array(items) => !items.is_empty() && items.iter().all(plist_value),
		Value::Object(items) => items
			.iter()
			.all(|(key, item)| text(key) && plist_value(item)),
		Value::Null => false,
	}
}

/// Ruvo が決める項目と、書き方の分からない値は受け付けない。
fn check_info_plist(values: &Map<String, Value>) -> Result<()> {
	for (key, value) in values {
		ensure!(
			!key.is_empty()
				&& key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'~')
				&& (!key.starts_with("CFBundle") || key == "CFBundleURLTypes"),
			"{key} cannot be set in infoPlist. Use entries such as NSCameraUsageDescription"
		);
		ensure!(plist_value(value), "Invalid infoPlist value for {key}");
		match key.as_str() {
			"CFBundleURLTypes" => ensure!(
				value
					.as_array()
					.is_some_and(|types| types.iter().all(|item| item["CFBundleURLSchemes"]
						.as_array()
						.is_some_and(|list| list
							.iter()
							.all(|s| s.as_str().is_some_and(crate::links::url_scheme))))),
				"Invalid CFBundleURLTypes or CFBundleURLSchemes"
			),
			"UIDeviceFamily" => ensure!(
				matches!(value.as_array().map(Vec::as_slice), Some([a]) if matches!(a.as_u64(), Some(1 | 2)))
					|| *value == serde_json::json!([1, 2])
					|| *value == serde_json::json!([2, 1]),
				"UIDeviceFamily needs 1 (iPhone), 2 (iPad), or both"
			),
			"MinimumOSVersion" => ensure!(
				value
					.as_str()
					.and_then(ios_version)
					.is_some_and(|v| v >= (15, 0)),
				"MinimumOSVersion must be at least 15.0 (major.minor)"
			),
			"NSAppTransportSecurity" => ensure!(
				value.is_object(),
				"NSAppTransportSecurity must be a dictionary"
			),
			_ => {}
		}
	}
	Ok(())
}

/// コンパイラの対象に使える iOS の主版と副版を数値で比べる。
pub fn ios_version(text: &str) -> Option<(u16, u8)> {
	let (major, minor) = text.split_once('.')?;
	let version = (major.parse().ok()?, minor.parse().ok()?);
	(text == format!("{}.{}", version.0, version.1)).then_some(version)
}

/// アプリ識別子は Apple と Android に共通の英数字と区切りに限定する。
fn valid_id(id: &str) -> bool {
	id.len() <= 200
		&& id.contains('.')
		&& !matches!(
			id.to_ascii_lowercase().as_str(),
			"dev.ruvo.shell" | "dev.ruvo.shell.macos"
		)
		&& id.split('.').all(|part| {
			part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
				&& part.bytes().all(|c| c.is_ascii_alphanumeric())
		})
}

/// `<base>` に書けるのは、同じサイトのフォルダーか `./` だけ。
fn valid_base(base: &str) -> bool {
	base == "./"
		|| (base.len() <= 200
			&& base.starts_with('/')
			&& base.ends_with('/')
			&& !base.contains("//")
			&& base
				.bytes()
				.all(|c| c.is_ascii_alphanumeric() || b"/-._~%".contains(&c)))
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 既定値を部分上書きし、複数の指定があっても同じホストを二度起動しない。
	#[test]
	fn partial_config_and_targets() {
		let dir = tempfile::tempdir().unwrap();

		assert!(Config::load(dir.path()).unwrap().development.preserve_state);
		fs::write(
			dir.path().join(CONFIG_FILE),
			"export default {
			name: '試作', platforms: ['web'], development: { openBrowser: false },
			build: { optimize: 'size', minify: false }
		}",
		)
		.unwrap();
		let config = Config::load(dir.path()).unwrap();

		assert_eq!(config.name, "試作");
		assert!(config.development.hot_reload && !config.development.open_browser);
		assert!(!config.build.minify && config.build.tree_shaking);
		assert!(matches!(config.build.optimize, Optimization::Size));
		assert_eq!(config.targets(vec![]).unwrap(), [Platform::Web]);
		assert_eq!(
			config.targets(vec![Platform::Web; 2]).unwrap(),
			[Platform::Web]
		);
		assert!(config.check_platform(Platform::Android).is_err());
	}

	/// 外部画像の指定を省いたときだけ配布用の自動判定に任せる。
	#[test]
	fn remote_image_selection() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join(CONFIG_FILE);

		assert_eq!(Config::load(dir.path()).unwrap().remote_images, None);

		for enabled in [true, false] {
			fs::write(&file, format!("export default {{remoteImages:{enabled}}}")).unwrap();
			let config = Config::load(dir.path()).unwrap();

			assert_eq!(config.remote_images, Some(enabled));
		}

		fs::write(&file, "export default {remoteImages:'false'}").unwrap();
		assert!(Config::load(dir.path()).is_err());
	}

	/// 設定とソースの定義を個数の上限なしに合わせ、重複と不正な名前を断る。
	#[test]
	fn widgets_from_config_and_source() {
		let define = |name: &str, size: Option<&str>| ruvo_compiler::WidgetDefinition {
			name: name.into(),
			kind: None,
			title: "今日".into(),
			size: size.map(str::to_string),
		};
		let list: String = (0..20)
			.map(|index| format!("{{ name: 'w-{index}', title: 'a' }},"))
			.collect();
		let source = format!("export default {{ widgets: [{list}] }}");
		let config = Config::parse_for(&source, None).unwrap();
		let widgets = config
			.all_widgets(&[define("today", Some("large")), define("week", None)])
			.unwrap();

		assert_eq!(widgets.len(), 22);
		assert_eq!(widgets[20].size, WidgetSize::Large);
		assert_eq!(widgets[21].size, WidgetSize::Small);
		assert!(config.all_widgets(&[define("w-3", None)]).is_err());
		assert!(config.all_widgets(&[define("Today", None)]).is_err());
	}

	/// 不正な識別子、設定ミスや秘密情報を含み得る追加項目は通さない。
	#[test]
	fn invalid_values() {
		for item in [
			"permissions: { location: 'approximate' }",
			"appId: 'dev.ruvo.app.local', permissions: { location: 'approximate' }",
			"appId: 'app.sample', permissions: { location: 'precise' }",
			"appId: 'app.sample', permissions: { background: true }",
			"appId: 'application'",
			"appId: 'a..b'",
			"appId: 'dev.ruvo.shell'",
			"appId: 'com.bad-application'",
			"appId: 'a.2name'",
			"version: '1.02.3'",
			"version: '1.0'",
			"name: '  '",
			"name: 'a\\nb'",
			"platforms: []",
			"platforms: ['ios', 'ios']",
			"development: { open: true }",
			"build: { signingKey: 'x' }",
			"build: { optimize: 'all' }",
			"permissions: { messages: { camera: '' } }",
			"permissions: { messages: { microphone: 'a' } }",
			"publicEnv: ['API_URL']",
			"publicEnv: ['RUVO_PUBLIC_SECRET']",
			"publicEnv: ['RUVO_PUBLIC_A', 'RUVO_PUBLIC_A']",
			"publicEnv: 'RUVO_PUBLIC_A'",
		] {
			assert!(
				Config::parse_for(&format!("export default {{ {item} }}"), None).is_err(),
				"{item}"
			);
		}
	}

	/// secretEnv には互換用の名前を指定できる。CLI が使う名前と重複は断る。
	#[test]
	fn secret_env_names() {
		let parse = |names: &str| {
			Config::parse_for(&format!("export default {{ secretEnv: {names} }}"), None)
		};

		assert!(parse("['LEGACY_URL', 'APP_LABEL']").is_ok());

		for names in [
			"['api_key']",
			"['1KEY']",
			"['RUVO_ANDROID_KEY_PASSWORD']",
			"['KEY', 'KEY']",
		] {
			assert!(parse(names).is_err(), "{names}");
		}
	}

	/// http を許すと、iOS と macOS だけに OS 向けの指定が加わる。
	#[test]
	fn allow_http_reaches_apple() {
		let load = |platform| {
			Config::parse_for("export default { allowHttp: true }", Some(platform)).unwrap()
		};
		let key = "NSAppTransportSecurity";

		assert!(load(Platform::Ios).info_plist.contains_key(key));
		assert!(load(Platform::Macos).info_plist.contains_key(key));
		assert!(load(Platform::Android).info_plist.is_empty());
		assert!(load(Platform::Android).allow_http);
		assert!(
			!Config::parse_for("export default {}", None)
				.unwrap()
				.allow_http
		);
	}

	/// 対象別のアイコンは一覧を置き換える。SDK と同じ規則で別名を検査する。
	#[test]
	fn alternate_icons_per_platform() {
		let source = "export default {
			icon: 'main.png', alternateIcons: { dark: 'dark.png' },
			ios: { alternateIcons: { night_2: 'night.png' } },
			android: { alternateIcons: {} }
		}";
		let icons = |os| Config::parse_for(source, os).unwrap().alternate_icons;

		assert_eq!(icons(None)["dark"], "dark.png");
		assert_eq!(icons(Some(Platform::Ios)).len(), 1);
		assert_eq!(icons(Some(Platform::Ios))["night_2"], "night.png");
		assert!(icons(Some(Platform::Android)).is_empty());

		for name in ["1a", "_a", &"a".repeat(41)] {
			let invalid = source.replace("night_2", &format!("'{name}'"));

			assert!(Config::parse_for(&invalid, Some(Platform::Ios)).is_err());
		}
	}

	/// 対象の欄は共通の値より優先し、ほかの対象には影響しない。
	#[test]
	fn platform_sections() {
		let source = "export default {
			appId: 'app.common', infoPlist: { NSMicrophoneUsageDescription: 'a' },
			ios: { appId: 'app.phone', permissions: { camera: 'c' }, signing: { identity: 'i' } },
			android: { usesPermissions: ['android.permission.VIBRATE'] },
			web: { lang: 'en' }
		}";
		let load = |platform| Config::parse_for(source, platform).unwrap();
		let ios = load(Some(Platform::Ios));

		assert_eq!(ios.identifier(Platform::Ios), "app.phone");
		assert_eq!(ios.permissions.messages.camera.as_deref(), Some("c"));
		assert_eq!(ios.signing.ios.identity.as_deref(), Some("i"));
		assert_eq!(ios.info_plist.len(), 1);
		assert_eq!(load(None).identifier(Platform::Linux), "app.common");
		let linux = Config::parse_for(
			"export default { linux: { icon: 'l.png' } }",
			Some(Platform::Linux),
		)
		.unwrap();

		assert_eq!(linux.icon.as_deref(), Some("l.png"));
		assert_eq!(load(Some(Platform::Android)).uses_permissions.len(), 1);
		assert_eq!(load(Some(Platform::Web)).web.lang.as_deref(), Some("en"));
		let base = |value: &str| {
			Config::parse_for(
				&format!("export default {{ web: {{ base: '{value}' }} }}"),
				Some(Platform::Web),
			)
		};

		assert_eq!(base("/app/").unwrap().web.base.as_deref(), Some("/app/"));
		assert!(base("./").is_ok());

		for bad in ["app/", "/app", "//example.com/", "/a\"b/", "/a b/"] {
			assert!(base(bad).is_err(), "{bad}");
		}

		let fixed = Config::parse_for(
			"export default { ios: { orientation: 'portrait' } }",
			Some(Platform::Ios),
		)
		.unwrap();

		assert_eq!(fixed.info_plist.len(), 2);

		for item in [
			"ios: { lang: 'en' }",
			"web: { signing: {} }",
			"android: { appId: 'x' }",
			"macos: 1",
			"usesPermissions: []",
			"android: { orientation: 'up' }",
			"alternateIcons: { 'Dark-1': 'd.png' }",
			"web: { alternateIcons: {} }",
		] {
			assert!(
				Config::parse_for(&format!("export default {{ {item} }}"), None).is_err(),
				"{item}"
			);
		}
	}
}
