//! iOS シミュレーター。`.app` を組み立て、`xcrun simctl` で起動する。

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

use crate::devices::{Simulator, simulators};
use anyhow::{Context, Result, bail};
use ruvo_protocol::{DEV_URL_ENV, TOKEN_ENV};

use super::{App, Driver, LaunchOptions};
use crate::cache::{Build, Toolchain};
use crate::signing::IosRelease;

const PACKAGE: &str = "ruvo-shell-ios";
const BUNDLE_ID: &str = "dev.ruvo.shell";
const DEPLOYMENT_TARGET: &str = "15.0";

/// 開発と確認はシミュレーターで行う。実機向けは、署名を指定した配布用の IPA だけを作る。
pub struct Ios {
	/// ストア向けに IPA を作るときの署名の指定。
	pub release: Option<IosRelease>,
}

impl Driver for Ios {
	/// 確認用はこのマシンの CPU に合うシミュレーター向け、配布用は実機向けに作る。
	fn build(&self, toolchain: &Toolchain) -> Result<Build> {
		let device = self.release.is_some();
		let target = if device {
			"aarch64-apple-ios"
		} else if toolchain.target.starts_with("aarch64") {
			"aarch64-apple-ios-sim"
		} else {
			"x86_64-apple-ios"
		};
		let kind = if device {
			"iphoneos"
		} else {
			"iphonesimulator"
		};
		let sdk = output(&["--sdk", kind, "--show-sdk-version"])?;

		Ok(Build {
			optimize: None,
			features: Default::default(),
			platform: "ios",
			package: PACKAGE,
			target: target.to_string(),
			env: vec![
				(
					"IPHONEOS_DEPLOYMENT_TARGET".into(),
					DEPLOYMENT_TARGET.into(),
				),
				("RUVO_IOS_SDK".into(), sdk.trim().into()),
			],
		})
	}

	/// 起動で使うシミュレーターの名前。一覧を取れないときの知らせは、起動に任せる。
	fn device_name(&self, options: &LaunchOptions) -> Option<String> {
		let list = simulators().ok()?;

		pick_device(&list, wanted_device(&list, options))
			.ok()
			.map(|device| device.name.clone())
	}

	/// 実行ファイルと Info.plist を `Ruvo.app` にまとめ、アドホック署名する。
	fn collect(&self, source: &Path, release_dir: &Path) -> Result<PathBuf> {
		super::apple::bundle(source, release_dir, PACKAGE)
	}

	/// 開発接続のないホストと、型検査済みのアプリをまとめる。
	fn package(
		&self,
		source: &Path,
		artifact: &Path,
		staging: &Path,
		app: &crate::package::CompiledApp,
	) -> Result<()> {
		match &self.release {
			Some(release) => super::ios_release::package(source, artifact, staging, app, release),
			None => super::apple::package(source, artifact, staging, app, false, false),
		}
	}

	/// アプリの Swift のコードがあれば、専用の開発用アプリを作る。
	fn develop(
		&self,
		source: &Path,
		artifact: &Path,
		code: &crate::native::NativeCode,
	) -> Result<Option<PathBuf>> {
		super::apple_native::develop(source, artifact, code, false)
	}

	/// シミュレーターを起動し、インストールしてアプリを開く。
	fn launch(
		&self,
		artifact: &Path,
		url: &str,
		token: &str,
		options: &LaunchOptions,
	) -> Result<Box<dyn App>> {
		let list = simulators()?;
		let device = pick_device(&list, wanted_device(&list, options))?;
		let udid = device.id.clone();

		eprintln!("Launching on {}", device.name);

		// 起動していなければ起動して、使えるようになるまで待つ。
		output(&["simctl", "bootstatus", &udid, "-b"])?;

		if !options.no_open {
			show_simulator(&udid);
		}

		let app = artifact
			.to_str()
			.context("The cache path is not valid UTF-8")?;

		output(&["simctl", "install", &udid, app])?;
		// 開発用アプリは全プロジェクトで共用するので、前に許した位置を引き継がない。
		output(&["simctl", "privacy", &udid, "reset", "location", BUNDLE_ID])?;

		// --console-pty はアプリが終わるまで戻らず、ログも流れる。
		let child = Command::new("xcrun")
			.args(["simctl", "launch", "--console-pty"])
			.args(["--terminate-running-process", &udid, BUNDLE_ID])
			.env(format!("SIMCTL_CHILD_{DEV_URL_ENV}"), url)
			.env(format!("SIMCTL_CHILD_{TOKEN_ENV}"), token)
			.env(
				format!("SIMCTL_CHILD_{}", ruvo_protocol::STORAGE_SCOPE_ENV),
				&options.storage_scope,
			)
			.stdin(Stdio::null())
			.spawn()
			.context("Cannot launch the app")?;

		Ok(Box::new(Simulated { child, udid }))
	}
}

/// 選択中の Xcode の構成に合わせ、Device Hub または従来の Simulator を選ぶ。
fn display_app(developer: &Path) -> Option<PathBuf> {
	let hub = developer.parent()?.join("Applications/DeviceHub.app");
	let simulator = developer.join("Applications/Simulator.app");

	[hub, simulator].into_iter().find(|app| app.is_dir())
}

/// 起動した端末の画面を出すための `open` の引数。Device Hub は端末を指す URL を開かないと
/// その端末が前に出ない。Simulator は起動するときに端末を受け取る。
fn show_arguments(app: Option<&Path>, udid: &str) -> Vec<Vec<String>> {
	let Some(app) = app else {
		return vec![vec!["-a".into(), "Simulator".into()]];
	};
	let path = app.to_string_lossy().into_owned();

	if app.ends_with("DeviceHub.app") {
		vec![vec![path], vec![format!("devices://device/open?id={udid}")]]
	} else {
		vec![vec![
			path,
			"--args".into(),
			"-CurrentDeviceUDID".into(),
			udid.into(),
		]]
	}
}

/// アプリの表示に失敗しても、端末へのインストールと接続は続ける。
fn show_simulator(udid: &str) {
	let selected = Command::new("xcode-select")
		.arg("-p")
		.output()
		.ok()
		.filter(|value| value.status.success())
		.and_then(|value| String::from_utf8(value.stdout).ok())
		.and_then(|path| display_app(Path::new(path.trim())));
	let shown = show_arguments(selected.as_deref(), udid)
		.into_iter()
		.all(|arguments| {
			Command::new("open")
				.args(arguments)
				.output()
				.is_ok_and(|value| value.status.success())
		});

	if !shown {
		eprintln!("Open the simulator screen with Device Hub or Simulator in Xcode");
	}
}

/// `xcrun` を実行して標準出力を返す。
fn output(args: &[&str]) -> Result<String> {
	let out = Command::new("xcrun")
		.args(args)
		.output()
		.context("Cannot run xcrun. Install Xcode")?;

	if !out.status.success() {
		let error = String::from_utf8_lossy(&out.stderr);

		bail!("xcrun {} failed: {}", args.join(" "), error.trim());
	}

	Ok(String::from_utf8(out.stdout)?)
}

/// 指定された端末。指定がなければ、今もある場合に限り前回の端末。
fn wanted_device<'a>(list: &[Simulator], options: &'a LaunchOptions) -> Option<&'a str> {
	options.device.as_deref().or_else(|| {
		options
			.previous_devices
			.get("ios")
			.map(String::as_str)
			.filter(|name| list.iter().any(|d| d.id == *name || d.name == *name))
	})
}

/// 使うシミュレーター。名前の指定がなければ、起動中の iPhone、
/// それもなければ一番新しい iOS の iPhone を選ぶ。
fn pick_device<'a>(list: &'a [Simulator], name: Option<&str>) -> Result<&'a Simulator> {
	let found = match name {
		// 大文字と小文字まで合う名前がなければ、区別せずに探す。
		Some(name) => list
			.iter()
			.find(|d| name == d.id || name == d.name)
			.or_else(|| {
				list.iter().find(|d| {
					name.eq_ignore_ascii_case(&d.id) || name.eq_ignore_ascii_case(&d.name)
				})
			}),
		None => list.iter().find(|d| d.name.starts_with("iPhone")),
	};

	found.with_context(|| match name {
		Some(name) => format!("\"{name}\" not found. Check with ruvo devices ios"),
		None => "No iPhone simulator. Add one in Xcode".to_string(),
	})
}

/// シミュレーターで動いているアプリ。
struct Simulated {
	child: Child,
	udid: String,
}

impl App for Simulated {
	/// アプリが終了すると simctl も終了する。
	fn exited(&mut self) -> Result<Option<ExitStatus>> {
		Ok(self.child.try_wait()?)
	}
}

impl Drop for Simulated {
	/// simctl を止めるだけではアプリが残るので、アプリも終了させる。
	fn drop(&mut self) {
		let _ = self.child.kill();
		let _ = self.child.wait();
		let _ = output(&["simctl", "terminate", &self.udid, BUNDLE_ID]);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 選んだ端末の ID を取り出す。
	fn pick_id(list: Vec<Simulator>, name: Option<&str>) -> Result<String> {
		pick_device(&list, name).map(|device| device.id.clone())
	}

	/// 複数の Xcode があっても、選択された開発環境の内部だけを調べる。
	#[test]
	fn picks_device_hub_or_simulator() {
		let dir = tempfile::tempdir().unwrap();
		let developer = dir.path().join("Developer");

		assert_eq!(display_app(&developer), None);
		let old = developer.join("Applications/Simulator.app");

		std::fs::create_dir_all(&old).unwrap();
		assert_eq!(display_app(&developer), Some(old));
		let hub = dir.path().join("Applications/DeviceHub.app");

		std::fs::create_dir_all(&hub).unwrap();
		assert_eq!(display_app(&developer), Some(hub));
	}

	/// Device Hub には端末の URL を、Simulator には端末の指定を渡す。
	#[test]
	fn shows_the_booted_device() {
		let hub = show_arguments(Some(Path::new("/x/DeviceHub.app")), "abc");
		let simulator = show_arguments(Some(Path::new("/x/Simulator.app")), "abc");

		assert_eq!(hub[1], ["devices://device/open?id=abc"]);
		assert_eq!(
			simulator[0],
			["/x/Simulator.app", "--args", "-CurrentDeviceUDID", "abc"]
		);
	}

	/// 起動中を優先し、次に新しい iOS を選ぶ。
	#[test]
	fn picks_a_simulator() {
		let mut list = serde_json::json!({"devices": {
			"com.apple.CoreSimulator.SimRuntime.iOS-17-5": [
				{"name": "iPhone 15", "udid": "old", "state": "Shutdown"}],
			"com.apple.CoreSimulator.SimRuntime.iOS-18-2": [
				{"name": "iPad Air", "udid": "ipad", "state": "Booted"},
				{"name": "iPhone 16", "udid": "new", "state": "Shutdown"},
				{"name": "iPhone 16 Pro", "udid": "pro", "state": "Shutdown"}],
			"com.apple.CoreSimulator.SimRuntime.watchOS-11-0": [],
		}});

		assert_eq!(
			pick_id(crate::devices::ios_devices(&list).unwrap(), None).unwrap(),
			"new"
		);
		assert_eq!(
			pick_id(crate::devices::ios_devices(&list).unwrap(), Some("pro")).unwrap(),
			"pro"
		);
		assert_eq!(
			pick_id(
				crate::devices::ios_devices(&list).unwrap(),
				Some("iPad Air")
			)
			.unwrap(),
			"ipad"
		);
		assert_eq!(
			pick_id(
				crate::devices::ios_devices(&list).unwrap(),
				Some("iphone 16 pro")
			)
			.unwrap(),
			"pro"
		);
		assert!(
			pick_id(
				crate::devices::ios_devices(&list).unwrap(),
				Some("iPhone 99")
			)
			.is_err()
		);
		list["devices"]["com.apple.CoreSimulator.SimRuntime.iOS-17-5"][0]["state"] =
			"Booted".into();
		assert_eq!(
			pick_id(crate::devices::ios_devices(&list).unwrap(), None).unwrap(),
			"old"
		);
	}
}
