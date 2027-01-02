//! App Store に送る IPA と、実機に直接入れる `.app` の仕上げ。実機向けの設定を足して署名する。
//!
//! 指定の証明書があれば、権限 (entitlements) はプロファイルに書かれたものをそのまま使う。
//! なければアプリが使う機能から権限を作り、Xcode の自動署名で書き出す。
//! 拡張機能は 指定した ID 向けの別のプロファイルで署名し、ウィジェットの表示データは、
//! 両方のプロファイルにある App Group で共有する。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use super::ios_provision;

use crate::package::{CompiledApp, escape};
use crate::signing::{IosKeys, IosRelease};
use crate::store::apple::{Account, export_options};

/// 本体の利用理由に、明示された場合だけ App Group の UserDefaults を加える。
fn privacy(shared: bool) -> String {
	let reason = if shared {
		"<string>1C8F.1</string>"
	} else {
		""
	};
	format!(
		r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
	<key>NSPrivacyAccessedAPITypes</key>
	<array>
		<dict>
			<key>NSPrivacyAccessedAPIType</key><string>NSPrivacyAccessedAPICategoryFileTimestamp</string>
			<key>NSPrivacyAccessedAPITypeReasons</key><array><string>C617.1</string></array>
		</dict>
		<dict>
			<key>NSPrivacyAccessedAPIType</key><string>NSPrivacyAccessedAPICategorySystemBootTime</string>
			<key>NSPrivacyAccessedAPITypeReasons</key><array><string>35F9.1</string></array>
		</dict>
		<dict>
			<key>NSPrivacyAccessedAPIType</key><string>NSPrivacyAccessedAPICategoryUserDefaults</string>
			<key>NSPrivacyAccessedAPITypeReasons</key><array><string>CA92.1</string>{reason}</array>
		</dict>
	</array>
</dict>
</plist>
"#
	)
}

/// 署名の前の、アプリと拡張機能の権限。
struct Prepared {
	app: PathBuf,
	widgets: PathBuf,
	/// ウィジェットの表示データを共有する App Group。
	group: Option<String>,
	team: String,
}

/// 実機向けのアプリを組み立て、署名して `Ruvo.ipa` にする。
pub(super) fn package(
	source: &Path,
	artifact: &Path,
	staging: &Path,
	data: &CompiledApp,
	release: &IosRelease,
) -> Result<()> {
	let work = tempfile::tempdir()?;
	let extension = !data.widgets.is_empty() || data.native.live_activities;
	// 実機に直接入れる場合は、証明書とプロファイルを Xcode に用意してもらう。
	let provisioned = match &release.signing {
		IosKeys::Development(development) => {
			Some(ios_provision::provision(development, data, work.path())?)
		}
		_ => None,
	};
	// 識別子や権限の足りない指定は、組み立てる前に知らせる。
	let prepared = match &release.signing {
		IosKeys::Manual {
			profile,
			widget_profile,
			..
		} => from_profiles(data, profile, widget_profile.as_deref(), work.path())?,
		IosKeys::Automatic(account) => from_features(data, account, work.path())?,
		IosKeys::Development(development) => {
			let provisioned = provisioned
				.as_ref()
				.context("Xcode did not create a provisioning profile")?;

			Prepared {
				app: provisioned.app.entitlements.clone(),
				widgets: provisioned
					.widgets
					.as_ref()
					.map(|widgets| widgets.entitlements.clone())
					.unwrap_or_default(),
				group: provisioned.group.clone(),
				team: development.account.team.clone(),
			}
		}
	};
	let built = work.path().join("built");

	super::apple::package(source, artifact, &built, data, false, true)?;
	let payload = work.path().join("Payload");
	let app = payload.join("Ruvo.app");

	fs::create_dir(&payload)?;
	fs::rename(built.join("Ruvo.app"), &app)?;
	let plist = app.join("Info.plist");

	device_settings(&plist, release.build_number)?;
	fs::write(
		app.join("PrivacyInfo.xcprivacy"),
		privacy(data.ios.shared_user_defaults),
	)?;
	let appex = app.join("PlugIns/RuvoWidgets.appex");

	if extension {
		let appex_plist = appex.join("Info.plist");

		device_settings(&appex_plist, release.build_number)?;

		// アプリと拡張機能が、表示データを置く場所を同じ名前で探す。
		if let Some(group) = &prepared.group {
			for target in [&plist, &appex_plist] {
				run(Command::new("plutil")
					.args(["-replace", "RuvoAppGroup", "-string", group])
					.arg(target))?;
			}
		}
	}

	// 自動署名の書き出しは、権限を仮の署名から読み取る。
	let identity = match &release.signing {
		IosKeys::Manual {
			identity,
			profile,
			widget_profile,
		} => {
			fs::copy(profile, app.join("embedded.mobileprovision"))?;

			if let Some(profile) = widget_profile.as_deref().filter(|_| extension) {
				fs::copy(profile, appex.join("embedded.mobileprovision"))?;
			}

			identity.as_str()
		}
		IosKeys::Automatic(_) => "-",
		IosKeys::Development(_) => {
			let provisioned = provisioned
				.as_ref()
				.context("Xcode did not create a provisioning profile")?;

			fs::copy(
				&provisioned.app.profile,
				app.join("embedded.mobileprovision"),
			)?;

			if let Some(widgets) = &provisioned.widgets {
				fs::copy(&widgets.profile, appex.join("embedded.mobileprovision"))?;
			}

			provisioned.app.identity.as_str()
		}
	};

	// 中の拡張機能は、本体より先に署名する。
	if extension {
		run(Command::new("codesign")
			.args(["--force", "--sign", identity, "--entitlements"])
			.arg(&prepared.widgets)
			.arg(&appex))?;
	}

	sign(&app, identity, &prepared.app)?;
	fs::create_dir(staging)?;

	// 実機に直接入れる場合は、固めずに `.app` を渡す。
	if matches!(release.signing, IosKeys::Development(_)) {
		run(Command::new("ditto")
			.arg(&app)
			.arg(staging.join("Ruvo.app")))?;
		return Ok(());
	}
	let archive = staging.join("Ruvo.xcarchive");
	let automatic = matches!(release.signing, IosKeys::Automatic(_));

	if automatic || release.submit.is_some() {
		write_archive(&archive, &app, data, release.build_number, &prepared.team)?;
	}

	match &release.signing {
		// 上で終えている。
		IosKeys::Development(_) => {}
		IosKeys::Manual { .. } => {
			run(Command::new("ditto")
				.args(["-c", "-k", "--keepParent"])
				.arg(&payload)
				.arg(staging.join("Ruvo.ipa")))?;
		}
		IosKeys::Automatic(account) => {
			let options = work.path().join("export.plist");
			let exported = work.path().join("export");

			fs::write(&options, export_options(&account.team, false))?;
			account.export(&archive, &options, &exported)?;
			let ipa = fs::read_dir(&exported)?
				.filter_map(Result::ok)
				.map(|entry| entry.path())
				.find(|path| path.extension().is_some_and(|extension| extension == "ipa"))
				.context("xcodebuild did not create an IPA")?;

			fs::copy(ipa, staging.join("Ruvo.ipa"))?;
		}
	}

	// アーカイブは、送るときだけ残す。
	if release.submit.is_none() && archive.is_dir() {
		fs::remove_dir_all(&archive)?;
	}

	Ok(())
}

/// 指定のプロファイルから権限を取り出す。
fn from_profiles(
	data: &CompiledApp,
	profile: &Path,
	widget_profile: Option<&Path>,
	work: &Path,
) -> Result<Prepared> {
	let entitlements = work.join("app.entitlements");
	let groups = entitlements_from(profile, data.identifier, work, &entitlements)?;

	// プロファイルにない権限は後から足せない。実機で必ず失敗するので、組み立てる前に知らせる。
	if data.native.apple_sign_in {
		let granted = run(Command::new("/usr/libexec/PlistBuddy")
			.args(["-c", "Print :com.apple.developer.applesignin:0"])
			.arg(&entitlements));

		ensure!(
			granted.is_ok(),
			"The provisioning profile does not allow Sign in with Apple. Enable the capability for {} and download the profile again",
			data.identifier
		);
	}

	if data.ios.app_attest {
		let environment = run(Command::new("/usr/libexec/PlistBuddy")
			.args([
				"-c",
				"Print :com.apple.developer.devicecheck.appattest-environment",
			])
			.arg(&entitlements));
		ensure!(
			environment
				.as_deref()
				.is_ok_and(|value| value == "production"),
			"The distribution profile for {} must allow App Attest in production",
			data.identifier
		);
	}
	let widget_entitlements = work.join("widgets.entitlements");
	let mut group = None;

	if !data.widgets.is_empty() || data.native.live_activities {
		let profile = widget_profile.context("The extension profile is missing")?;
		let shared =
			entitlements_from(profile, &data.widget_identifier, work, &widget_entitlements)?;

		if !data.widgets.is_empty() {
			group = Some(
				groups
					.into_iter()
					.find(|group| shared.contains(group))
					.context(
						"Widgets need the same App Group in both the app and extension profiles",
					)?,
			);
		}
	}

	// 送るときのアーカイブに書くチーム。
	let team = run(Command::new("/usr/libexec/PlistBuddy")
		.args(["-c", "Print :com.apple.developer.team-identifier"])
		.arg(&entitlements))
	.unwrap_or_default();

	Ok(Prepared {
		app: entitlements,
		widgets: widget_entitlements,
		group,
		team,
	})
}

/// アプリが使う機能から権限を作る。App Group は `group.<appId>` にする。
fn from_features(data: &CompiledApp, account: &Account, work: &Path) -> Result<Prepared> {
	let team = &account.team;
	let group = (!data.widgets.is_empty()).then(|| format!("group.{}", data.identifier));
	let shared = group.as_ref().map_or_else(String::new, |group| {
		format!(
			"<key>com.apple.security.application-groups</key><array><string>{group}</string></array>"
		)
	});
	let write = |path: &Path, identifier: &str, extra: &str| {
		fs::write(
			path,
			format!(
				r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
<key>application-identifier</key><string>{team}.{identifier}</string>
<key>com.apple.developer.team-identifier</key><string>{team}</string>
<key>get-task-allow</key><false/>
<key>keychain-access-groups</key><array><string>{team}.{identifier}</string></array>
{shared}{extra}
</dict>
</plist>
"#
			),
		)
	};
	let mut extra = String::new();

	if data.native.apple_sign_in {
		extra +=
			"<key>com.apple.developer.applesignin</key><array><string>Default</string></array>";
	}

	if data.native.push {
		extra += "<key>aps-environment</key><string>production</string>";
	}

	if data.ios.app_attest {
		extra += "<key>com.apple.developer.devicecheck.appattest-environment</key><string>production</string>";
	}

	let app = work.join("app.entitlements");
	let widgets = work.join("widgets.entitlements");

	write(&app, data.identifier, &extra)?;
	write(&widgets, &data.widget_identifier, "")?;

	Ok(Prepared {
		app,
		widgets,
		group,
		team: team.clone(),
	})
}

/// Xcode が書き出しと送信に使う形のアーカイブを作る。
fn write_archive(
	archive: &Path,
	app: &Path,
	data: &CompiledApp,
	build_number: u32,
	team: &str,
) -> Result<()> {
	let applications = archive.join("Products/Applications");
	let identifier = escape(data.identifier);
	let version = escape(data.version);
	let date = run(Command::new("date").args(["-u", "+%Y-%m-%dT%H:%M:%SZ"]))?;

	fs::create_dir_all(&applications)?;
	run(Command::new("ditto")
		.arg(app)
		.arg(applications.join("Ruvo.app")))?;
	fs::write(
		archive.join("Info.plist"),
		format!(
			r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
	<key>ApplicationProperties</key>
	<dict>
		<key>ApplicationPath</key><string>Applications/Ruvo.app</string>
		<key>CFBundleIdentifier</key><string>{identifier}</string>
		<key>CFBundleShortVersionString</key><string>{version}</string>
		<key>CFBundleVersion</key><string>{build_number}</string>
		<key>SigningIdentity</key><string>-</string>
		<key>Team</key><string>{team}</string>
	</dict>
	<key>ArchiveVersion</key><integer>2</integer>
	<key>CreationDate</key><date>{date}</date>
	<key>Name</key><string>Ruvo</string>
	<key>SchemeName</key><string>Ruvo</string>
</dict>
</plist>
"#
		),
	)?;
	Ok(())
}

/// プロファイルの権限を取り出し、ワイルドカードをこのアプリの識別子に置き換える。
/// 使える App Group の一覧を返す。
fn entitlements_from(
	source: &Path,
	identifier: &str,
	work: &Path,
	output: &Path,
) -> Result<Vec<String>> {
	let profile = work.join("profile.plist");

	run(Command::new("security")
		.args(["cms", "-D", "-i"])
		.arg(source)
		.arg("-o")
		.arg(&profile))?;
	let extract = |key: &str| {
		run(Command::new("plutil")
			.args(["-extract", key, "raw", "-o", "-"])
			.arg(&profile))
	};
	let prefix = extract("ApplicationIdentifierPrefix.0")?;
	let allowed = extract("Entitlements.application-identifier")?;
	let wanted = format!("{prefix}.{identifier}");
	let matches = match allowed.strip_suffix('*') {
		Some(start) => wanted.starts_with(start),
		None => wanted == allowed,
	};

	ensure!(
		matches,
		"The provisioning profile is not for appId ({identifier})"
	);
	run(Command::new("plutil")
		.args(["-extract", "Entitlements", "xml1", "-o"])
		.arg(output)
		.arg(&profile))?;
	run(Command::new("plutil")
		.args(["-replace", "application-identifier", "-string", &wanted])
		.arg(output))?;

	if extract("Entitlements.keychain-access-groups").is_ok() {
		let groups = serde_json::json!([wanted]).to_string();

		run(Command::new("plutil")
			.args(["-replace", "keychain-access-groups", "-json", &groups])
			.arg(output))?;
	}

	// 開発用のプロファイルで署名した IPA は、ストアに送れない。
	if extract("Entitlements.get-task-allow").is_ok_and(|value| value == "true") {
		eprintln!(
			"Warning: this is a development profile. The App Store needs a distribution profile"
		);
	}

	// 名前にピリオドを含む項目は、PlistBuddy で 1 件ずつ読む。
	let groups = (0..)
		.map_while(|index| {
			run(Command::new("/usr/libexec/PlistBuddy")
				.arg("-c")
				.arg(format!(
					"Print :Entitlements:com.apple.security.application-groups:{index}"
				))
				.arg(&profile))
			.ok()
		})
		.collect();

	Ok(groups)
}

/// Xcode を使わないビルドで足りない、実機向けの項目を Info.plist に書く。
fn device_settings(plist: &Path, build_number: u32) -> Result<()> {
	let sdk = |option: &str| run(Command::new("xcrun").args(["--sdk", "iphoneos", option]));
	let version = sdk("--show-sdk-version")?;
	let sdk_build = sdk("--show-sdk-build-version")?;
	let xcode = run(Command::new("xcodebuild").arg("-version"))?;
	let (xcode_version, xcode_build) = xcode_info(&xcode)?;
	let os_build = run(Command::new("sw_vers").arg("-buildVersion"))?;
	let number = build_number.to_string();
	let sdk_name = format!("iphoneos{version}");

	for (key, value) in [
		("CFBundleVersion", number.as_str()),
		("BuildMachineOSBuild", &os_build),
		("DTCompiler", "com.apple.compilers.llvm.clang.1_0"),
		("DTPlatformName", "iphoneos"),
		("DTPlatformVersion", &version),
		("DTPlatformBuild", &sdk_build),
		("DTSDKName", &sdk_name),
		("DTSDKBuild", &sdk_build),
		("DTXcode", &xcode_version),
		("DTXcodeBuild", &xcode_build),
	] {
		run(Command::new("plutil")
			.args(["-replace", key, "-string", value])
			.arg(plist))?;
	}

	for (key, value) in [
		("CFBundleSupportedPlatforms", r#"["iPhoneOS"]"#),
		("UIRequiredDeviceCapabilities", r#"["arm64"]"#),
	] {
		run(Command::new("plutil")
			.args(["-replace", key, "-json", value])
			.arg(plist))?;
	}

	Ok(())
}

/// `xcodebuild -version` の出力を、`1620` の形の版とビルド番号にする。
fn xcode_info(output: &str) -> Result<(String, String)> {
	let mut lines = output.lines();
	let version = lines
		.next()
		.and_then(|line| line.strip_prefix("Xcode "))
		.context("Cannot read the Xcode version")?;
	let build = lines
		.next()
		.and_then(|line| line.strip_prefix("Build version "))
		.context("Cannot read the Xcode build number")?;
	let mut parts = version
		.split('.')
		.map(|part| part.parse::<u32>().unwrap_or(0));
	let mut next = || parts.next().unwrap_or(0);
	let (major, minor, patch) = (next(), next(), next());

	Ok((format!("{:02}{minor}{patch}", major), build.to_owned()))
}

/// 中のライブラリから順に署名し、全体を確かめる。
fn sign(app: &Path, identity: &str, entitlements: &Path) -> Result<()> {
	let frameworks = app.join("Frameworks");

	if frameworks.is_dir() {
		for entry in fs::read_dir(&frameworks)? {
			run(Command::new("codesign")
				.args(["--force", "--sign", identity])
				.arg(entry?.path()))?;
		}
	}

	run(Command::new("codesign")
		.args(["--force", "--sign", identity, "--entitlements"])
		.arg(entitlements)
		.arg(app))?;
	run(Command::new("codesign")
		.args(["--verify", "--strict"])
		.arg(app))?;
	Ok(())
}

/// 道具を実行し、前後の空白を除いた出力を返す。
fn run(command: &mut Command) -> Result<String> {
	let name = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {name}. Install Xcode"))?;

	ensure!(
		result.status.success(),
		"{name} failed. {}",
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}
