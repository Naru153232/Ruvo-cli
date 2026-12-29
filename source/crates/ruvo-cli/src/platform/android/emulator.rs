//! 開発用 Android 仮想端末の選択と起動。USB やネットワーク接続の実機には送信しない。

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::devices::avd_names;
use crate::doctor::android_home;

/// アプリを導入してよい、起動済みの仮想端末。すべての操作でシリアル番号を明示する。
#[derive(Debug, Clone)]
pub struct Device {
	adb: PathBuf,
	serial: String,
	pub abi: ruvo_android_package::Abi,
}

/// SDK のインストール先からツールを探す。
fn tool(folder: &str, name: &str) -> Result<PathBuf> {
	let path = android_home()
		.context("Set ANDROID_HOME")?
		.join(folder)
		.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));

	ensure!(
		path.is_file(),
		"{} does not exist. Check ruvo doctor android",
		path.display()
	);
	Ok(path)
}

/// adb の一覧から、ローカルの Android Emulator だけを抽出する。
fn serials(list: &str) -> impl Iterator<Item = &str> {
	list.lines().filter_map(|line| {
		let mut fields = line.split_whitespace();
		let serial = fields.next()?;
		let port: u16 = serial.strip_prefix("emulator-")?.parse().ok()?;

		(port > 0 && fields.next()? == "device").then_some(serial)
	})
}

/// Android の ABI から対応するビルド種別を取得する。
fn abi(name: &str) -> Result<ruvo_android_package::Abi> {
	ruvo_android_package::Abi::from_device(name)
		.with_context(|| format!("Android CPU {name} is not supported. Use arm64-v8a or x86_64"))
}

/// 起動中なら AVD 名とシリアルの両方で選べる。無指定なら起動中の端末を優先する。
fn running(adb: &std::path::Path, requested: Option<&str>) -> Result<Option<Device>> {
	let devices = Command::new(adb)
		.arg("devices")
		.output()
		.context("Cannot start adb")?;

	ensure!(devices.status.success(), "adb devices failed");

	for serial in serials(&String::from_utf8(devices.stdout)?) {
		let device = Device {
			adb: adb.to_owned(),
			serial: serial.to_string(),
			abi: ruvo_android_package::Abi::Arm64,
		};
		let Ok(name) = device.read(&["emu", "avd", "name"]) else {
			continue;
		};

		if requested.is_none_or(|wanted| wanted == serial || name.lines().next() == Some(wanted)) {
			return Ok(Some(device));
		}
	}

	Ok(None)
}

/// 指定の名前の端末が起動中か、同じ名前の AVD があるかを調べる。
pub fn available(name: &str) -> bool {
	let running = tool("platform-tools", "adb")
		.and_then(|adb| running(&adb, Some(name)))
		.is_ok_and(|device| device.is_some());

	running || avd_names().is_ok_and(|names| names.iter().any(|avd| avd == name))
}

impl Device {
	/// 指定した端末だけに adb コマンドを送る。
	pub fn command(&self) -> Command {
		let mut command = Command::new(&self.adb);

		command.args(["-s", &self.serial]);
		command
	}

	/// CLI に渡した引数は表示せず、失敗した操作と adb のエラーを示す。
	pub fn read(&self, args: &[&str]) -> Result<String> {
		let result = self.command().args(args).output()?;

		ensure!(
			result.status.success(),
			"adb {} failed. {}",
			args[0],
			String::from_utf8_lossy(&result.stderr).trim()
		);
		Ok(String::from_utf8(result.stdout)?.trim().to_string())
	}

	/// AVD の名前。取れないときは None。
	pub fn name(&self) -> Option<String> {
		let text = self.read(&["emu", "avd", "name"]).ok()?;

		text.lines()
			.next()
			.map(str::trim)
			.filter(|name| !name.is_empty())
			.map(String::from)
	}

	/// 利用可能な端末の起動を待ち、OS バージョンと ABI を端末から取得する。
	pub fn connect(requested: Option<&str>) -> Result<Self> {
		let adb = tool("platform-tools", "adb")?;
		let mut device = match running(&adb, requested)? {
			Some(device) => device,
			None => start(&adb, requested)?,
		};
		let deadline = Instant::now() + Duration::from_secs(150);

		while !device
			.read(&["shell", "getprop", "sys.boot_completed"])
			.is_ok_and(|v| v == "1")
		{
			ensure!(
				Instant::now() < deadline,
				"Android did not finish booting in time"
			);
			thread::sleep(Duration::from_secs(1));
		}

		let api: u32 = device
			.read(&["shell", "getprop", "ro.build.version.sdk"])?
			.parse()?;

		ensure!(
			api >= ruvo_android_package::MIN_SDK,
			"Android 8.0 (API 26) or later is required"
		);
		device.abi = abi(&device.read(&["shell", "getprop", "ro.product.cpu.abi"])?)?;
		eprintln!(
			"Android virtual device {} • API {api} • {}",
			device.serial,
			device.abi.rust_target()
		);
		Ok(device)
	}
}

/// 既存の AVD のうち指定のものだけ起動する。開発終了後もエミュレーター自体は残す。
fn start(adb: &std::path::Path, requested: Option<&str>) -> Result<Device> {
	let names = avd_names()?;
	let name = names
		.iter()
		.find(|name| requested.is_none_or(|s| s == name.as_str()))
		.context("No usable virtual device. Check with ruvo devices android")?;

	eprintln!("Starting Android virtual device {name}");
	let mut emulator = Command::new(tool("emulator", "emulator")?);

	// dev を Ctrl-C で終えても、端末が巻き添えで停止しないようにする。
	#[cfg(unix)]
	std::os::unix::process::CommandExt::process_group(&mut emulator, 0);
	let mut child = emulator
		.args(["-avd", name])
		.stdin(Stdio::null())
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.spawn()?;
	let deadline = Instant::now() + Duration::from_secs(120);

	loop {
		if let Some(device) = running(adb, Some(name))? {
			thread::spawn(move || child.wait());
			return Ok(device);
		}

		if let Some(status) = child.try_wait()? {
			bail!("The emulator exited while booting ({status})");
		}

		ensure!(
			Instant::now() < deadline,
			"The virtual device did not connect in time"
		);
		thread::sleep(Duration::from_millis(800));
	}
}

/// テストの adb は対象を絞った記録用コマンドに差し替える。
#[cfg(all(test, unix))]
pub fn test_device(binary: PathBuf) -> Device {
	Device {
		adb: binary,
		serial: "emulator-5554".to_string(),
		abi: ruvo_android_package::Abi::Arm64,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 実機、ネットワーク経由の端末、未認証、オフラインの端末は自動選択しない。
	#[test]
	fn selects_only_running_emulators() {
		let rows = "List of devices attached\nUSB01 device\n192.0.2.1:5555 device\nemulator-5554 device\nemulator-5556 offline\nemulator-5558 unauthorized\nemulator-fake device\n";

		assert_eq!(serials(rows).collect::<Vec<_>>(), vec!["emulator-5554"]);
	}

	/// 対応 ABI は二種類だけに限定する。
	#[test]
	fn targets_match_the_device() {
		assert_eq!(
			abi("arm64-v8a").unwrap().rust_target(),
			"aarch64-linux-android"
		);
		assert_eq!(abi("x86_64").unwrap().rust_target(), "x86_64-linux-android");
		assert!(abi("armeabi-v7a").is_err());
	}
}
