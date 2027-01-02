//! 型検査したアプリとオフライン用ホストを組み合わせ、完成したディレクトリだけを公開する。

use crate::output;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use ruvo_protocol::Resources;

use crate::branding::Branding;
use crate::cache::{self, Optimization, Setup, Toolchain};
use crate::config::Config;
use crate::native::NativeCode;
use crate::optimize;
use crate::platform::Platform;
use crate::project;
use crate::signing::{DesktopSigning, IosKeys, Release};
use crate::symbols;

/// 1 回のビルドでユーザーが指定した条件。
pub struct Request {
	pub platform: Platform,
	pub root: PathBuf,
	pub entry: String,
	pub out_dir: Option<PathBuf>,
	/// 配布しない対応表と照合用の一覧の置き場所。
	pub symbols: Option<PathBuf>,
	pub config: Config,
	/// ストア向けと iOS の実機向けに作るときの署名の指定。
	pub release: Option<Release>,
	/// Android の実機に入れるときの、端末の CPU。
	pub device_abi: Option<ruvo_android_package::Abi>,
}

impl Request {
	/// アプリの再ビルドに Rust の再コンパイルを必要としないように本体を再利用する。
	///
	/// 作成した配布物の大きさと場所を返す。
	pub fn build(
		&self,
		source: &Path,
		home: &Path,
		toolchain: &Toolchain,
	) -> Result<(u64, PathBuf)> {
		let platform = self.platform;

		ensure!(
			matches!(
				platform,
				Platform::Web
					| Platform::Macos
					| Platform::Linux
					| Platform::Windows
					| Platform::Ios
					| Platform::Android
			),
			"Release builds for {} are not supported yet",
			platform.name()
		);
		let root = self.root.canonicalize()?;
		let relative = self
			.out_dir
			.clone()
			.unwrap_or_else(|| Path::new("dist").join(platform.name()));
		// 素材の指定の誤りは、時間のかかる処理の前に知らせる。
		let branding = Branding::resolve(&root, &self.config, platform)?;
		let widget_identifier = self
			.config
			.ios
			.widget_bundle_id
			.clone()
			.unwrap_or_else(|| format!("{}.widgets", self.config.identifier(platform)));
		let ios_resources =
			crate::platform::ios_resources::Resources::resolve(&root, &self.config.ios.resources)?;
		let desktop = DesktopSigning::resolve(platform, &self.config)?;
		let files = project::checked(&root, source, &self.entry)?;
		let build = self.config.build;
		// debug の配布版は、JS、CSS、画像を書いたとおりに残して原因を追えるようにする。
		let debug = matches!(build.optimize, Optimization::Debug);
		let code = NativeCode::of(&root, &files)?;
		let minify = build.minify && !debug;
		let bundle = files.package_configured(
			build.tree_shaking,
			minify,
			self.symbols.is_some(),
			self.config.remote_images,
		)?;
		let widgets = self.config.all_widgets(&files.widgets)?;
		let mut features = bundle.features;

		// ウィジェットの SDK を取り込んでも、種類の定義がなければホストに組み込まない。
		features.widgets &= !widgets.is_empty();
		let output = output::Output::new(&root, &relative)?;
		let symbols = (self.symbols.as_ref())
			.map(|path| symbols::prepare(&root, path, &relative))
			.transpose()?;
		// 拡張機能には専用のプロファイルが要る。ビルドの前に知らせる。
		if let Some(Release::Ios(release)) = &self.release
			&& let IosKeys::Manual { widget_profile, .. } = &release.signing
			&& (features.widgets || features.native.live_activities)
		{
			ensure!(
				widget_profile.is_some(),
				"Widgets and Live Activities need a profile for {} in RUVO_IOS_WIDGET_PROVISIONING_PROFILE or signing.ios.widgetProvisioningProfile",
				widget_identifier
			);
		}
		let driver = match (&self.release, self.device_abi) {
			(Some(release), _) => platform.release_driver(release)?,
			(None, Some(abi)) => platform.device_driver(abi)?,
			(None, None) => platform.driver(None)?,
		};
		let artifact = match cache::prepare(
			home,
			source,
			toolchain,
			driver.as_ref(),
			Some((
				build.optimize,
				features,
				self.config
					.info_plist
					.get("MinimumOSVersion")
					.and_then(|v| v.as_str()),
			)),
		)? {
			Setup::Cached(path) | Setup::Built(path) => path,
		};
		let mut styles = files.styles;
		let mut assets = files.assets;

		if !debug {
			// CSS は JS と同じく `build.minify` に従う。画像は見た目を変えない情報だけを外す。
			if build.minify {
				for style in &mut styles {
					style.css = optimize::css(&style.css);
				}
			}

			for asset in &mut assets {
				optimize::asset(asset);
			}
		}

		let resources = Resources {
			allow_http: self.config.allow_http,
			styles,
			assets,
		};
		// ブラウザは文字列として読むので、Web だけは素材も JSON に入れる。
		let resources = if platform == Platform::Web {
			serde_json::to_vec(&resources)?
		} else {
			resources.pack()?
		};
		let staging = output.staging();
		let app = CompiledApp {
			js: bundle.code,
			minify,
			debug,
			notifications: features.notifications,
			location: features.location,
			camera: features.camera,
			// 権限の指定は通信と同じなので、接続だけのアプリにも通信を許す。
			network: features.network || features.websocket,
			clipboard: features.clipboard,
			biometrics: features.biometrics,
			audio: features.audio,
			video: features.video,
			native: features.native,
			code: Some(&code),
			info_plist: &self.config.info_plist,
			allow_http: self.config.allow_http,
			uses_permissions: &self.config.uses_permissions,
			web: &self.config.web,
			build_number: self.config.build_number.unwrap_or(1),
			orientation: self.config.orientation,
			meta_data: &self.config.meta_data,
			messages: &self.config.permissions.messages,
			widget_identifier,
			ios_resources,
			ios: &self.config.ios,
			widgets: if features.widgets { &widgets } else { &[] },
			resources,
			name: &self.config.name,
			version: &self.config.version,
			identifier: self.config.identifier(platform),
			links: &self.config.links,
			branding,
		};

		driver.package(source, &artifact, &staging, &app)?;

		if let Some(signing) = &desktop {
			crate::platform::sign_desktop(signing, &staging)?;
		}

		// 途中で失敗しても、前の配布物と対応表の組が残るように、書き終えてから両方を入れ替える。
		if let Some(symbols) = &symbols {
			let identity = serde_json::json!({
				"platform": platform.name(),
				"identifier": app.identifier,
				"version": app.version,
				"buildNumber": app.build_number,
				"optimize": build.optimize.name(),
				"ruvo": env!("CARGO_PKG_VERSION"),
			});

			symbols::write(
				&symbols.staging(),
				&staging,
				bundle.map.as_deref().unwrap_or_default(),
				identity,
			)?;
		}

		let published = output.publish()?;

		if let Some(symbols) = symbols {
			symbols.publish()?;
		}

		Ok(published)
	}
}

/// 標準の配布先にある生成物だけを対象とする。全対象の照合が済むまで削除しない。
pub fn clean(root: &Path, only: Option<Platform>, dry_run: bool) -> Result<()> {
	let root = root.canonicalize()?;
	let mut outputs = Vec::new();

	for platform in [
		Platform::Web,
		Platform::Macos,
		Platform::Linux,
		Platform::Windows,
		Platform::Ios,
		Platform::Android,
	] {
		if only.is_some_and(|target| platform != target) {
			continue;
		}

		let relative = Path::new("dist").join(platform.name());

		if root.join(&relative).try_exists()? {
			outputs.push(output::Output::new(&root, &relative)?);
		}
	}

	if outputs.is_empty() {
		println!("No build to delete");
	}

	for output in outputs {
		output.remove(dry_run)?;
	}

	Ok(())
}

/// 配布ホストが解釈できるファイルだけを保持する。
pub struct CompiledApp<'a> {
	pub name: &'a str,
	pub version: &'a str,
	pub identifier: &'a str,
	pub widget_identifier: String,
	pub ios_resources: crate::platform::ios_resources::Resources,
	pub ios: &'a crate::config::IosPackage,
	/// 検査済みのリンクの接頭辞。
	pub links: &'a [String],
	pub js: String,
	/// ホストの JS と CSS も圧縮する。
	pub minify: bool,
	/// 原因を調べるための配布版。記号を残す。
	pub debug: bool,
	pub notifications: bool,
	pub location: bool,
	pub camera: bool,
	/// 通信を使う。
	pub network: bool,
	/// クリップボードの読み取りや画像を使う。
	pub clipboard: bool,
	/// 生体認証を使う。
	pub biometrics: bool,
	pub audio: bool,
	pub video: bool,
	/// iOS の OS 固有の機能のうち、アプリが使うもの。
	pub native: ruvo_compiler::NativeModules,
	/// アプリのソースに書かれた Swift、Java、Kotlin、C++。
	pub code: Option<&'a NativeCode>,
	/// 暗号化しない通信を許すか。
	pub allow_http: bool,
	/// iOS と macOS の Info.plist に足す項目。
	pub info_plist: &'a serde_json::Map<String, serde_json::Value>,
	/// 利用目的の説明のうち、設定で置き換えた文。
	pub messages: &'a crate::config::Messages,
	/// 中身を送る処理を含むアプリのウィジェット。
	pub widgets: &'a [crate::config::Widget],
	/// Android のマニフェストに足す権限。
	pub uses_permissions: &'a [String],
	/// ストアと OS が新旧を比べる通し番号。
	pub build_number: u32,
	/// Android の画面の向き。
	pub orientation: Option<crate::config::Orientation>,
	/// Android のマニフェストの meta-data。
	pub meta_data: &'a std::collections::BTreeMap<String, String>,
	/// Web のページの指定。
	pub web: &'a crate::config::WebPage,
	pub resources: Vec<u8>,
	/// Apple と Android の配布版に入れるアイコンと起動画面。
	pub branding: Branding,
}

/// 文字列を HTML と XML のテキストや属性に埋め込めるようにする。
pub fn escape(text: &str) -> String {
	text.replace('&', "&amp;")
		.replace('<', "&lt;")
		.replace('>', "&gt;")
		.replace('"', "&quot;")
		.replace('\'', "&apos;")
}

impl CompiledApp<'_> {
	/// アプリ名を HTML と XML のテキストや属性に埋め込めるようにする。
	pub fn escaped_name(&self) -> String {
		escape(self.name)
	}

	/// 画面コードと、スタイル・素材のデータを別のファイルとして保存する。
	pub fn write(&self, root: &Path) -> Result<()> {
		fs::create_dir_all(root)?;
		fs::write(root.join("application.js"), &self.js)?;
		fs::write(root.join("resources.json"), &self.resources)?;
		Ok(())
	}
}

/// ローカルで生成できる形式か確認する。署名・実機向け処理を伴う配布形式と区別する。
pub fn check_format(platform: Platform, format: Option<&str>) -> Result<()> {
	let Some(format) = format else { return Ok(()) };
	let valid = match platform {
		Platform::Android => "apk",
		Platform::Ios | Platform::Macos => "app",
		Platform::Web => "html",
		Platform::Linux | Platform::Windows => "folder",
		_ => anyhow::bail!("{} has no distribution host", platform.name()),
	};

	ensure!(
		format == valid,
		"Use --format {valid} for local {} builds. Store AAB/IPA output and distribution certificate signing are not supported here",
		platform.name()
	);
	Ok(())
}

/// `--release` で作れる形式か確認する。
pub fn check_release_format(platform: Platform, format: &str) -> Result<()> {
	ensure!(
		matches!(
			(platform, format),
			(Platform::Android, "aab") | (Platform::Ios, "ipa")
		),
		"--release produces aab for Android and ipa for iOS"
	);
	Ok(())
}

/// テストで共通の配布データを渡す。借りている設定は検査が終わるまでここで保持する。
#[cfg(test)]
pub(crate) fn with_test_app<T>(name: &str, inspect: impl FnOnce(CompiledApp<'_>) -> T) -> T {
	let app = CompiledApp {
		js: String::new(),
		minify: true,
		debug: false,
		notifications: false,
		location: false,
		camera: false,
		network: false,
		clipboard: false,
		biometrics: false,
		audio: false,
		video: false,
		native: Default::default(),
		code: None,
		info_plist: &Default::default(),
		allow_http: false,
		messages: &Default::default(),
		widget_identifier: "com.example.app.widgets".to_owned(),
		ios_resources: Default::default(),
		ios: &Default::default(),
		widgets: &[],
		uses_permissions: &[],
		web: &Default::default(),
		build_number: 1,
		orientation: None,
		meta_data: &Default::default(),
		resources: Vec::new(),
		name,
		version: "1.0.0",
		identifier: "com.example.app",
		links: &[],
		branding: Default::default(),
	};

	inspect(app)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 拡張子だけ変えてストア用の成果物と誤認させない。
	#[test]
	fn reject_mismatched_formats() {
		assert!(check_format(Platform::Android, Some("apk")).is_ok());
		assert!(check_format(Platform::Android, Some("aab")).is_err());
		assert!(check_format(Platform::Ios, Some("ipa")).is_err());
		assert!(check_format(Platform::Web, Some("apk")).is_err());
	}

	/// タイトルや属性の途中に記号があっても別の要素を作らない。
	#[test]
	fn name_is_plain_text() {
		with_test_app("A & B <名前> \"' ", |app| {
			assert_eq!(app.escaped_name(), "A &amp; B &lt;名前&gt; &quot;&apos; ");
		});
	}

	/// 一つでもユーザーによる編集があれば、他の出力も残す。対象を絞ることもできる。
	#[test]
	fn clean_unchanged_outputs_only() -> Result<()> {
		let base = tempfile::tempdir()?;
		let root = base.path();

		for dir in ["dist/web", "dist/ios"] {
			let output = output::Output::new(root, Path::new(dir))?;

			fs::create_dir(output.staging())?;
			fs::write(output.staging().join("test"), dir)?;
			output.publish()?;
		}

		clean(root, None, true)?;
		assert!(root.join("dist/web/test").is_file());
		fs::write(root.join("dist/ios/user"), "編集後")?;
		assert!(clean(root, None, false).is_err());
		assert!(root.join("dist/web/test").is_file());
		clean(root, Some(Platform::Web), false)?;
		assert!(!root.join("dist/web").exists());
		assert_eq!(fs::read_to_string(root.join("dist/ios/user"))?, "編集後");
		Ok(())
	}
}
