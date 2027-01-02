//! Android 仮想端末の起動とアプリ接続。

mod branding;
mod emulator;
mod session;

use anyhow::{Context, Result};
use ruvo_android_package::{
	Abi, AndroidSdk, ApkInputs, AppCode, BundleSigning, LIBRARY_FILE, NativeLibrary, PackagedApp,
	SHELL_PACKAGE,
};
use ruvo_compiler::NativeLanguage;
use std::path::{Path, PathBuf};

use super::{App, Driver, LaunchOptions};
use crate::cache::{Build, Toolchain};
use crate::config::Orientation;
use crate::config::{Config, WidgetSize};
use crate::native::{NativeCode, dependencies, jvm, reuse};
use crate::signing::AndroidRelease;

/// 配布版のマニフェストで http を止める指定。`allowHttp` のアプリだけ true に置き換える。
const CLEARTEXT_OFF: &str = r#"android:usesCleartextTraffic="false""#;

/// 予約した通知の表示と、再起動後の予約し直しを受け持つ。ほかのアプリからは呼べない。
const NOTIFICATION_RECEIVER: &str = r#"<receiver
			android:name="dev.ruvo.shell.NotificationReceiver"
			android:exported="false">
			<intent-filter>
				<action android:name="android.intent.action.BOOT_COMPLETED" />
				<action android:name="android.intent.action.MY_PACKAGE_REPLACED" />
			</intent-filter>
		</receiver>"#;

/// ruvo/background-tasks の予約を OS が始めるサービス。OS だけが呼べる。
const BACKGROUND_SERVICE: &str = r#"<service
			android:name="dev.ruvo.shell.BackgroundJobs"
			android:exported="false"
			android:permission="android.permission.BIND_JOB_SERVICE" />"#;

/// setup はホスト CPU に対応した ABI を選び、dev は接続した仮想端末の ABI を使う。
pub struct Android {
	sdk: AndroidSdk,
	device: Option<emulator::Device>,
	abi: Abi,
	/// ストア向けに AAB を作るときの署名の指定。
	release: Option<AndroidRelease>,
}

impl Android {
	/// ウィジェットの種類ごとの受け口を、アプリの dex の後ろに加える。名前が同じ間は使い回す。
	fn add_widget_classes(
		&self,
		widgets: &[ruvo_android_package::Widget],
		code: &Path,
	) -> Result<()> {
		let names: Vec<_> = widgets.iter().map(|widget| widget.name).collect();
		let output = tempfile::tempdir()?;
		let mut key = reuse::Key::new()?;

		key.feed(self.sdk.fingerprint());
		names.iter().for_each(|name| key.feed(name));
		reuse::reuse("android-widgets", key, output.path(), |stage| {
			Ok(self.sdk.compile_widgets(&names, stage)?)
		})?;
		Ok(ruvo_android_package::add_dex(
			&output.path().join("classes.dex"),
			code,
		)?)
	}

	/// ストアが求める arm64 の AAB を作る。端末は使わない。
	pub fn release(release: AndroidRelease) -> Result<Self> {
		Ok(Self {
			sdk: AndroidSdk::find()?,
			device: None,
			abi: Abi::Arm64,
			release: Some(release),
		})
	}

	/// つないだ実機の CPU に合わせて APK を作る。仮想端末は使わない。
	pub fn for_device(abi: Abi) -> Result<Self> {
		Ok(Self {
			sdk: AndroidSdk::find()?,
			device: None,
			abi,
			release: None,
		})
	}

	/// SDK を先に検査してから、dev のときだけ指定された仮想端末を起動する。
	pub fn new(options: Option<&LaunchOptions>) -> Result<Self> {
		let sdk = AndroidSdk::find()?;
		let device = options
			.map(|opt| {
				// 前回の端末は、今もある場合だけ使う。
				let wanted = opt.device.as_deref().or_else(|| {
					opt.previous_devices
						.get("android")
						.map(String::as_str)
						.filter(|name| emulator::available(name))
				});

				emulator::Device::connect(wanted)
			})
			.transpose()?;
		let abi = device
			.as_ref()
			.map(|d| d.abi)
			.unwrap_or(if cfg!(target_arch = "aarch64") {
				Abi::Arm64
			} else {
				Abi::X86_64
			});

		Ok(Self {
			sdk,
			device,
			abi,
			release: None,
		})
	}
}

/// アプリの Java と Kotlin のソース。
struct CodeFiles {
	bridge: PathBuf,
	table: String,
	java: Vec<PathBuf>,
	kotlin: Vec<PathBuf>,
	jars: Vec<PathBuf>,
}

impl CodeFiles {
	/// import された実装がなければ None。補助のファイルだけでは入れない。
	fn new(source: &Path, code: &NativeCode, sdk: &AndroidSdk) -> Result<Option<Self>> {
		if code.sources(&jvm::LANGUAGES).is_empty() {
			return Ok(None);
		}

		let mut jars = code.jars();

		jars.extend(dependencies::android(
			code.root(),
			&Config::load(code.root())?.dependencies.android,
			&sdk.java_tool("jar"),
		)?);
		Ok(Some(Self {
			bridge: source.join("crates").join(SHELL_PACKAGE).join("usercode"),
			table: jvm::table(code),
			java: code.files(NativeLanguage::Java),
			kotlin: code.files(NativeLanguage::Kotlin),
			jars,
		}))
	}

	fn inputs(&self) -> AppCode<'_> {
		AppCode {
			bridge: &self.bridge,
			table: &self.table,
			java: &self.java,
			kotlin: &self.kotlin,
			jars: &self.jars,
		}
	}

	/// Java と Kotlin、jar、道具の版が同じ間は、前回の dex を使う。
	fn compile(&self, sdk: &AndroidSdk, output: &Path) -> Result<()> {
		let mut key = reuse::Key::new()?;

		key.feed(sdk.code_fingerprint());
		key.feed(crate::cache::fingerprint(&self.bridge)?.1);
		key.feed(&self.table);

		// 言語ごとの数を先に書き、同じファイルが別の一覧に移った場合も区別する。
		for files in [&self.java, &self.kotlin, &self.jars] {
			key.feed(files.len().to_le_bytes());

			for file in files {
				key.file(file)?;
			}
		}

		reuse::reuse("android", key, output, |stage| {
			Ok(sdk.compile_code(&self.inputs(), stage)?)
		})
	}

	/// ソースに書かれた権限のうち、マニフェストにまだないものを足す。
	fn add_permissions(&self, manifest: &mut String) -> Result<()> {
		let texts = self
			.java
			.iter()
			.chain(&self.kotlin)
			.map(std::fs::read_to_string)
			.collect::<std::io::Result<Vec<_>>>()?;

		add_permissions(manifest, &jvm::permissions(&texts));
		Ok(())
	}
}

/// 画面の向きと meta-data を書く。
fn add_settings(
	manifest: &mut String,
	orientation: Option<Orientation>,
	meta_data: &std::collections::BTreeMap<String, String>,
) {
	if let Some(orientation) = orientation {
		let value = match orientation {
			Orientation::Portrait => "portrait",
			Orientation::Landscape => "sensorLandscape",
		};

		*manifest = manifest.replacen(
			"android:name=\"dev.ruvo.shell.MainActivity\"",
			&format!(
				"android:name=\"dev.ruvo.shell.MainActivity\"\n\t\t\tandroid:screenOrientation=\"{value}\""
			),
			1,
		);
	}

	for (name, value) in meta_data {
		let line = format!(
			"<meta-data android:name=\"{}\" android:value=\"{}\" />",
			crate::package::escape(name),
			crate::package::escape(value)
		);

		*manifest = manifest.replacen("</application>", &format!("\t{line}\n\t</application>"), 1);
	}
}

/// マニフェストにまだない権限を足す。
fn add_permissions(manifest: &mut String, names: &[impl std::fmt::Display]) {
	for name in names {
		let quoted = format!("\"{name}\"");
		// アプリ名やウィジェットのラベルなど、別の要素の値は権限の宣言に数えない。
		let declared = manifest
			.split("<uses-permission")
			.skip(1)
			.filter_map(|part| part.split_once('>'))
			.any(|(attributes, _)| attributes.contains(&quoted));

		if !declared {
			let line = format!("<uses-permission android:name={quoted} />");
			*manifest = manifest.replacen("<application", &format!("{line}\n\t<application"), 1);
		}
	}
}

/// 通信 API、外部画像、メディア、ネイティブの文書表示で権限を一つだけ共有する。
fn add_internet(
	manifest: &mut String,
	network: bool,
	media: bool,
	native: ruvo_compiler::NativeModules,
) {
	if network || media || native.web_view || native.pdf {
		add_permissions(manifest, &["android.permission.INTERNET"]);
	}
}

/// 端末の状態、予約、連絡先などを使うアプリに要る権限。
fn device_permissions(used: ruvo_compiler::NativeModules) -> String {
	let mut names = Vec::new();

	// Android 14 以降は、通信を条件にする予約にも状態を読む権限が要る。
	if used.system || used.background {
		names.push("ACCESS_NETWORK_STATE");
	}

	if used.system {
		names.push("DETECT_SCREEN_CAPTURE");
	}

	if used.motion {
		names.push("ACTIVITY_RECOGNITION");
	}

	if used.contacts {
		names.extend(["READ_CONTACTS", "WRITE_CONTACTS"]);
	}

	if used.calendar {
		names.extend(["READ_CALENDAR", "WRITE_CALENDAR"]);
	}

	names
		.iter()
		.map(|name| format!("<uses-permission android:name=\"android.permission.{name}\" />"))
		.collect::<Vec<_>>()
		.join("\n\t")
}

/// リソースへの参照を表す記号も、ラベルでは文字そのものとして扱う。
fn label(escaped: &str) -> String {
	if escaped.starts_with(['@', '?']) {
		format!("\\{escaped}")
	} else {
		escaped.to_owned()
	}
}

impl Driver for Android {
	/// 端末と SDK の組み合わせごとに成果物をキャッシュする。
	fn build(&self, _toolchain: &Toolchain) -> Result<Build> {
		let mut env = self.sdk.cargo_env(self.abi);

		env.push(("RUVO_ANDROID_SDK".into(), self.sdk.fingerprint().into()));
		Ok(Build {
			optimize: None,
			features: Default::default(),
			platform: "android",
			package: SHELL_PACKAGE,
			target: self.abi.rust_target().into(),
			env,
		})
	}

	/// Java 側の Activity とネイティブライブラリを開発用 APK にまとめる。
	fn collect(&self, source: &Path, release_dir: &Path) -> Result<PathBuf> {
		let output = release_dir.join("Ruvo.apk");

		self.sdk.package(&ApkInputs {
			shell: &source.join("crates").join(SHELL_PACKAGE),
			libraries: &[NativeLibrary {
				abi: self.abi,
				path: &release_dir.join(LIBRARY_FILE),
			}],
			output: &output,
		})?;
		Ok(output)
	}

	/// Rust と Java はホストの変更時だけビルドし、APK の署名とアプリの同梱は毎回行う。
	fn collect_packaged(
		&self,
		source: &Path,
		release_dir: &Path,
		features: ruvo_compiler::NativeFeatures,
	) -> Result<PathBuf> {
		Ok(self.sdk.prepare_app_host(
			&source.join("crates").join(SHELL_PACKAGE),
			release_dir,
			ruvo_android_package::AppFeatures {
				storage: features.storage || features.files,
				haptics: features.haptics,
				notifications: features.notifications,
				camera: features.camera,
				location: features.location,
				widgets: features.widgets,
				network: features.network,
				secrets: features.secrets,
				biometrics: features.biometrics,
				share: features.share,
				picker: features.picker,
				clipboard: features.clipboard,
				audio: features.audio,
				video: features.video,
				native: features.native.app,
				photos: features.native.photos,
				device: features.native.motion || features.native.system,
				background: features.native.background,
				contacts: features.native.contacts,
				calendar: features.native.calendar,
				web_view: features.native.web_view,
				pdf: features.native.pdf,
			},
		)?)
	}

	/// 標準の Java 起動処理とアプリを同梱し、開発鍵でローカル確認用 APK に署名する。
	fn package(
		&self,
		source: &Path,
		artifact: &Path,
		staging: &Path,
		app: &crate::package::CompiledApp,
	) -> Result<()> {
		std::fs::create_dir(staging)?;
		let shell = source.join("crates").join(SHELL_PACKAGE);
		let name = label(&app.escaped_name());
		let widgets: Vec<_> = app
			.widgets
			.iter()
			.map(|widget| (widget, label(&crate::package::escape(&widget.title))))
			.collect();
		let widgets: Vec<_> = widgets
			.iter()
			.map(|(widget, label)| ruvo_android_package::Widget {
				name: &widget.name,
				label,
				size: match widget.size {
					WidgetSize::Small => ruvo_android_package::WidgetSize::Small,
					WidgetSize::Medium => ruvo_android_package::WidgetSize::Medium,
					WidgetSize::Large => ruvo_android_package::WidgetSize::Large,
				},
			})
			.collect();
		let mut manifest = std::fs::read_to_string(shell.join("packaged/AndroidManifest.xml"))?
			.replace(
				"<!-- RUVO_APPROXIMATE_LOCATION -->",
				if app.location {
					r#"<uses-permission android:name="android.permission.ACCESS_COARSE_LOCATION" />"#
				} else {
					""
				},
			)
			.replace(
				"<!-- RUVO_LOCAL_NOTIFICATIONS -->",
				if app.notifications {
					r#"<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
	<uses-permission android:name="android.permission.RECEIVE_BOOT_COMPLETED" />"#
				} else {
					""
				},
			)
			.replace(
				"<!-- RUVO_NOTIFICATION_RECEIVER -->",
				if app.notifications {
					NOTIFICATION_RECEIVER
				} else {
					""
				},
			)
			.replace(
				CLEARTEXT_OFF,
				if app.allow_http {
					"android:usesCleartextTraffic=\"true\""
				} else {
					CLEARTEXT_OFF
				},
			)
			.replace(
				"<!-- RUVO_BIOMETRICS -->",
				if app.biometrics {
					r#"<uses-permission android:name="android.permission.USE_BIOMETRIC" />"#
				} else {
					""
				},
			)
			.replace("<!-- RUVO_DEVICE -->", &device_permissions(app.native))
			.replace(
				"<!-- RUVO_BACKGROUND -->",
				if app.native.background {
					BACKGROUND_SERVICE
				} else {
					""
				},
			)
			.replace(
				"<!-- RUVO_CLIPBOARD -->",
				&if app.clipboard {
					format!(
						r#"<provider android:name="dev.ruvo.shell.ClipImageProvider" android:authorities="{}.clipboard" android:exported="false" android:grantUriPermissions="true" />"#,
						app.identifier
					)
				} else {
					String::new()
				},
			)
			.replace(
				"<!-- RUVO_LINKS -->",
				&crate::links::intent_filters(app.links),
			)
			.replace(
				"package=\"dev.ruvo.app.local\"",
				&format!("package=\"{}\"", app.identifier),
			)
			.replace(
				"android:versionName=\"0.1.0\"",
				&format!("android:versionName=\"{}\"", app.version),
			)
			.replace(
				"android:label=\"Ruvo\"",
				&format!("android:label=\"{name}\""),
			)
			// 利用者が決めた名前を、ほかの置き換えの対象にしないよう最後に入れる。
			.replace(
				"<!-- RUVO_WIDGETS -->",
				&ruvo_android_package::widget_receivers(&widgets),
			);

		add_internet(
			&mut manifest,
			app.network,
			app.audio || app.video,
			app.native,
		);
		add_permissions(&mut manifest, app.uses_permissions);
		let res = tempfile::tempdir()?;
		let code_dex = tempfile::tempdir()?;
		let files = match app.code {
			Some(code) => CodeFiles::new(source, code, &self.sdk)?,
			None => None,
		};

		if let Some(files) = &files {
			files.compile(&self.sdk, code_dex.path())?;
			files.add_permissions(&mut manifest)?;
		}

		if !widgets.is_empty() {
			self.add_widget_classes(&widgets, code_dex.path())?;
		}

		branding::apply(&app.branding, res.path(), &mut manifest)?;

		for (name, bytes) in ruvo_android_package::widget_resources(&widgets) {
			let path = res.path().join(name);

			if let Some(folder) = path.parent() {
				std::fs::create_dir_all(folder)?;
			}

			std::fs::write(path, bytes)?;
		}

		let has_resources =
			app.branding.icon.is_some() || app.branding.splash.is_some() || !widgets.is_empty();

		let libraries = [NativeLibrary {
			abi: self.abi,
			path: &artifact.join(LIBRARY_FILE),
		}];
		let shell = source.join("crates").join(SHELL_PACKAGE);
		let dex = artifact.join("classes.dex");

		manifest = manifest.replace(
			"android:versionCode=\"1\"",
			&format!("android:versionCode=\"{}\"", app.build_number),
		);
		add_settings(&mut manifest, app.orientation, app.meta_data);

		let packaged = PackagedApp {
			script: app.js.as_bytes(),
			resources: &app.resources,
			manifest: &manifest,
			dex: &dex,
			res: has_resources.then(|| res.path()),
			code: (files.is_some() || !widgets.is_empty()).then(|| code_dex.path()),
		};

		if let Some(release) = &self.release {
			self.sdk.bundle_app(
				&ApkInputs {
					shell: &shell,
					libraries: &libraries,
					output: &staging.join("Ruvo.aab"),
				},
				packaged,
				release.bundletool.as_deref(),
				BundleSigning {
					keystore: &release.keystore,
					alias: &release.alias,
					store_password_env: release.store_password_env,
					key_password_env: release.key_password_env,
					password: release.password.as_deref(),
				},
			)?;
			return Ok(());
		}

		self.sdk.package_app(
			&ApkInputs {
				shell: &shell,
				libraries: &libraries,
				output: &staging.join("Ruvo.apk"),
			},
			packaged,
		)?;
		eprintln!(
			"The APK for {} is signed with a local test key",
			self.abi.android_name()
		);
		Ok(())
	}

	/// アプリの Java と Kotlin があれば、開発用 APK に加える。
	///
	/// 権限はマニフェストを作り直さないと増やせないので、開発用アプリの権限のままにする。
	fn develop(
		&self,
		source: &Path,
		artifact: &Path,
		code: &NativeCode,
	) -> Result<Option<PathBuf>> {
		let Some(files) = CodeFiles::new(source, code, &self.sdk)? else {
			return Ok(None);
		};
		let folder = code.cached("android", &jvm::LANGUAGES, artifact, |stage| {
			let output = stage.join("Ruvo.apk");

			Ok(self.sdk.add_code(artifact, &files.inputs(), &output)?)
		})?;

		Ok(Some(folder.join("Ruvo.apk")))
	}

	/// 接続した仮想端末の AVD 名。
	fn device_name(&self, _options: &LaunchOptions) -> Option<String> {
		self.device.as_ref()?.name()
	}

	/// 準備した端末に APK と今回の接続設定を渡す。
	fn launch(
		&self,
		artifact: &Path,
		url: &str,
		token: &str,
		options: &LaunchOptions,
	) -> Result<Box<dyn App>> {
		let device = self
			.device
			.clone()
			.context("Specify an Android virtual device")?;

		if let Some(name) = device.name() {
			eprintln!("Launching on {name}");
		}

		session::launch(device, artifact, url, token, &options.storage_scope)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 開発マシンの仮想端末を起動する。明示して実行する結合検査だけで使う。
	#[test]
	#[ignore = "Android SDK と作成済みの AVD が必要"]
	fn connect_to_avd() {
		let device = emulator::Device::connect(None).unwrap();

		assert!(matches!(
			device.abi.rust_target(),
			"aarch64-linux-android" | "x86_64-linux-android"
		));
	}
}

#[cfg(test)]
mod manifest_tests {
	use super::*;

	/// 複数の機能とアプリの明示指定が同じ権限を要求しても一度だけ入れる。
	#[test]
	fn internet_permission_is_shared() {
		let xml = include_str!("../../../../ruvo-shell-android/packaged/AndroidManifest.xml");
		let name = "android.permission.INTERNET";

		for (network, media, web, count) in [
			(false, false, false, 0),
			(true, false, false, 1),
			(false, true, false, 1),
			(false, false, true, 1),
			(true, true, true, 1),
		] {
			let mut manifest = xml.to_owned();
			let native = ruvo_compiler::NativeModules {
				web_view: web,
				..Default::default()
			};
			add_internet(&mut manifest, network, media, native);
			assert_eq!(manifest.matches(name).count(), count);
			add_permissions(&mut manifest, &[name, name]);
			assert_eq!(manifest.matches(name).count(), 1);
		}
	}

	/// 権限名と同じラベルでも宣言を足し、ほかの属性を含む既存の宣言は重複させない。
	#[test]
	fn permissions_are_matched_only_on_declarations() {
		let name = "android.permission.INTERNET";
		let mut manifest = format!(
			r#"<manifest>
				<uses-permission android:maxSdkVersion="28" android:name = "android.permission.CAMERA" />
				<application android:label="{name}" />
			</manifest>"#
		);

		add_internet(&mut manifest, true, false, Default::default());
		add_permissions(&mut manifest, &[name, "android.permission.CAMERA"]);
		assert_eq!(manifest.matches("<uses-permission ").count(), 2);
		assert_eq!(
			manifest
				.matches(&format!("android:name=\"{name}\""))
				.count(),
			1
		);
	}

	/// 配布版の実際のマニフェストに、画面の向きが書かれる。
	#[test]
	fn orientation_reaches_the_packaged_manifest() {
		let mut manifest =
			include_str!("../../../../ruvo-shell-android/packaged/AndroidManifest.xml").to_owned();

		add_settings(
			&mut manifest,
			Some(Orientation::Portrait),
			&Default::default(),
		);
		assert!(manifest.contains("android:screenOrientation=\"portrait\""));
	}

	/// `allowHttp` で置き換える指定が、配布版の実際のマニフェストに一つだけある。
	#[test]
	fn packaged_manifest_blocks_http() {
		let manifest = include_str!("../../../../ruvo-shell-android/packaged/AndroidManifest.xml");

		assert_eq!(manifest.matches(CLEARTEXT_OFF).count(), 1);
	}
}
