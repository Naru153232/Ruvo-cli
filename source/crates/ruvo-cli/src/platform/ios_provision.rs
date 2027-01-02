//! 実機に直接入れるための、開発用の署名をそろえる。
//!
//! 証明書、端末の登録、プロビジョニングプロファイルは Xcode にしか作れない。そのため、同じ ID の
//! 空のアプリを Xcode に自動署名でビルドさせ、できた証明書、プロファイル、権限を本体の署名に使う。
//! 無料のアカウント (Personal Team) でも使える。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use crate::package::CompiledApp;
use crate::store::apple::Account;

/// 署名に使うアカウントと、登録する端末。
#[derive(Debug, Clone)]
pub struct Development {
	pub account: Account,
	/// 端末の UDID。
	pub device: String,
}

/// 1 つの ID 分の署名の材料。
pub(super) struct Signature {
	/// 証明書の SHA-1。同じ名前の証明書が複数あっても取り違えない。
	pub identity: String,
	pub profile: PathBuf,
	pub entitlements: PathBuf,
}

/// 本体と拡張機能の署名の材料。
pub(super) struct Provisioned {
	pub app: Signature,
	pub widgets: Option<Signature>,
	/// ウィジェットの表示データを共有する App Group。
	pub group: Option<String>,
}

/// アプリが使う権限で、本体と拡張機能の分を用意する。
pub(super) fn provision(
	development: &Development,
	data: &CompiledApp,
	work: &Path,
) -> Result<Provisioned> {
	if data.widgets.is_empty() {
		return sign(development, data, None, work);
	}

	let group = format!("group.{}", data.identifier);

	match sign(development, data, Some(&group), work) {
		// App Group を Xcode が登録できなくても、本体は入れられるようにする。
		Err(error) if error.to_string().contains("application-groups") => {
			eprintln!("{error}");
			eprintln!(
				"Warning: Xcode could not register the App Group ({group}). Installing without it, so widgets cannot show app data. To fix it, add {group} to both App IDs in Xcode (Signing & Capabilities) or on the Apple developer website, then run again"
			);
			sign(development, data, None, work)
		}
		result => result,
	}
}

/// 本体と拡張機能の空のアプリを作って署名する。
fn sign(
	development: &Development,
	data: &CompiledApp,
	group: Option<&str>,
	work: &Path,
) -> Result<Provisioned> {
	let identifier = data.identifier;
	let shared = group.map_or_else(String::new, |group| {
		format!(
			"<key>com.apple.security.application-groups</key><array><string>{group}</string></array>"
		)
	});
	let mut extra = format!(
		"<key>keychain-access-groups</key><array><string>$(AppIdentifierPrefix){identifier}</string></array>{shared}"
	);

	if data.native.apple_sign_in {
		extra +=
			"<key>com.apple.developer.applesignin</key><array><string>Default</string></array>";
	}

	if data.native.push {
		extra += "<key>aps-environment</key><string>development</string>";
	}

	eprintln!("Preparing development signing with Xcode");
	let app = build_stub(development, identifier, &extra, &work.join("sign-app"))?;
	let widgets = (!data.widgets.is_empty() || data.native.live_activities)
		.then(|| {
			build_stub(
				development,
				&data.widget_identifier,
				&shared,
				&work.join("sign-widgets"),
			)
		})
		.transpose()?;

	Ok(Provisioned {
		app,
		widgets,
		group: group.map(str::to_owned),
	})
}

/// 空のアプリを Xcode で作り、署名の材料を取り出す。
fn build_stub(
	development: &Development,
	identifier: &str,
	entitlements: &str,
	folder: &Path,
) -> Result<Signature> {
	let project = folder.join("Stub.xcodeproj");
	let schemes = project.join("xcshareddata/xcschemes");
	let requested = folder.join("requested.entitlements");

	fs::create_dir_all(&schemes)?;
	fs::write(project.join("project.pbxproj"), PROJECT)?;
	fs::write(schemes.join("Stub.xcscheme"), SCHEME)?;
	fs::write(folder.join("main.c"), "int main(void)\n{\n\treturn 0;\n}\n")?;
	fs::write(
		&requested,
		format!(
			r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>{entitlements}</dict>
</plist>
"#
		),
	)?;

	let derived = folder.join("derived");
	let mut command = Command::new("xcodebuild");

	command
		.arg("-project")
		.arg(&project)
		.args(["-scheme", "Stub", "-configuration", "Debug"])
		.args(["-destination", &format!("id={}", development.device)])
		.arg("-derivedDataPath")
		.arg(&derived)
		.args([
			"-allowProvisioningUpdates",
			"-allowProvisioningDeviceRegistration",
		]);
	development.account.authenticate(&mut command);
	command
		.arg("build")
		.arg(format!("PRODUCT_BUNDLE_IDENTIFIER={identifier}"))
		.arg(format!("DEVELOPMENT_TEAM={}", development.account.team))
		.arg(format!("CODE_SIGN_ENTITLEMENTS={}", requested.display()));

	let result = command
		.output()
		.context("Cannot run xcodebuild. Install Xcode")?;

	if !result.status.success() {
		let log = format!(
			"{}{}",
			String::from_utf8_lossy(&result.stdout),
			String::from_utf8_lossy(&result.stderr)
		);
		let lines: Vec<&str> = log.lines().filter(|line| line.contains("error")).collect();

		bail!("xcodebuild failed. {}", lines.join("\n"));
	}

	let app = derived.join("Build/Products/Debug-iphoneos/Stub.app");
	let profile = app.join("embedded.mobileprovision");

	ensure!(
		profile.is_file(),
		"Xcode did not create a provisioning profile"
	);

	// Xcode が実際に付けた権限を、そのまま本体に使う。
	let granted = folder.join("granted.entitlements");
	let output = Command::new("codesign")
		.args(["-d", "--entitlements", "-", "--xml"])
		.arg(&app)
		.output()?;

	ensure!(output.status.success(), "Cannot read the code signature");
	fs::write(&granted, output.stdout)?;

	let certificate = folder.join("certificate");
	let mut extract = std::ffi::OsString::from("--extract-certificates=");

	extract.push(&certificate);
	ensure!(
		Command::new("codesign")
			.arg("-d")
			.arg(extract)
			.arg(&app)
			.output()?
			.status
			.success(),
		"Cannot read the code signature"
	);
	let output = Command::new("shasum")
		.args(["-a", "1"])
		.arg(folder.join("certificate0"))
		.output()?;
	let identity = String::from_utf8_lossy(&output.stdout)
		.split_whitespace()
		.next()
		.context("Cannot read the code signature")?
		.to_owned();

	Ok(Signature {
		identity,
		profile,
		entitlements: granted,
	})
}

/// C のファイル 1 つだけのアプリのプロジェクト。ID、チーム、権限はコマンドで渡す。
const PROJECT: &str = r#"// !$*UTF8*$!
{
	archiveVersion = 1;
	classes = {};
	objectVersion = 56;
	objects = {
		A00000000000000000000001 = {isa = PBXProject; buildConfigurationList = A00000000000000000000002; compatibilityVersion = "Xcode 14.0"; mainGroup = A00000000000000000000003; productRefGroup = A00000000000000000000003; projectDirPath = ""; projectRoot = ""; targets = (A00000000000000000000004); };
		A00000000000000000000002 = {isa = XCConfigurationList; buildConfigurations = (A00000000000000000000005); defaultConfigurationName = Debug; };
		A00000000000000000000003 = {isa = PBXGroup; children = (A00000000000000000000006, A00000000000000000000007); sourceTree = "<group>"; };
		A00000000000000000000004 = {isa = PBXNativeTarget; buildConfigurationList = A00000000000000000000008; buildPhases = (A00000000000000000000009); buildRules = (); dependencies = (); name = Stub; productName = Stub; productReference = A00000000000000000000007; productType = "com.apple.product-type.application"; };
		A00000000000000000000005 = {isa = XCBuildConfiguration; buildSettings = {SDKROOT = iphoneos; IPHONEOS_DEPLOYMENT_TARGET = 15.0; }; name = Debug; };
		A00000000000000000000006 = {isa = PBXFileReference; lastKnownFileType = sourcecode.c.c; path = main.c; sourceTree = "<group>"; };
		A00000000000000000000007 = {isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = Stub.app; sourceTree = BUILT_PRODUCTS_DIR; };
		A00000000000000000000008 = {isa = XCConfigurationList; buildConfigurations = (A0000000000000000000000A); defaultConfigurationName = Debug; };
		A00000000000000000000009 = {isa = PBXSourcesBuildPhase; buildActionMask = 2147483647; files = (A0000000000000000000000B); runOnlyForDeploymentPostprocessing = 0; };
		A0000000000000000000000A = {isa = XCBuildConfiguration; buildSettings = {CODE_SIGN_STYLE = Automatic; GENERATE_INFOPLIST_FILE = YES; PRODUCT_NAME = Stub; REGISTER_APP_GROUPS = YES; TARGETED_DEVICE_FAMILY = "1,2"; }; name = Debug; };
		A0000000000000000000000B = {isa = PBXBuildFile; fileRef = A00000000000000000000006; };
	};
	rootObject = A00000000000000000000001;
}
"#;

/// `-destination` の指定にはスキームが要る。
const SCHEME: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Scheme LastUpgradeVersion="1600" version="1.7">
	<BuildAction parallelizeBuildables="YES" buildImplicitDependencies="YES">
		<BuildActionEntries>
			<BuildActionEntry buildForRunning="YES" buildForTesting="NO" buildForProfiling="NO" buildForArchiving="NO" buildForAnalyzing="NO">
				<BuildableReference BuildableIdentifier="primary" BlueprintIdentifier="A00000000000000000000004" BuildableName="Stub.app" BlueprintName="Stub" ReferencedContainer="container:Stub.xcodeproj"/>
			</BuildActionEntry>
		</BuildActionEntries>
	</BuildAction>
</Scheme>
"#;
