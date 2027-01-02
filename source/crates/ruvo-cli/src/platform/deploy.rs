//! `ruvo build <対象> --install`: つないだ実機を選び、作った配布版を入れて開く。
//!
//! 開発サーバーには接続しない。iOS は Xcode の `devicectl`、Android は `adb` を使う。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use ruvo_android_package::Abi;
use serde_json::Value;

use super::Platform;
use crate::doctor::android_home;

/// 入れる先の実機。
#[derive(Debug, Clone)]
pub struct Device {
	/// iOS は UDID、Android は adb のシリアル番号。
	pub id: String,
	pub name: String,
	/// Android の実機の CPU。iOS は None。
	pub abi: Option<Abi>,
}

/// 指定の端末を返す。指定がなく 1 台なら、その端末。複数のときと、値なしの `--device` は一覧から選ぶ。
pub fn find(platform: Platform, requested: Option<&str>) -> Result<Device> {
	let mut devices = match platform {
		Platform::Ios => ios_devices()?,
		Platform::Android => android_devices(requested)?,
		_ => bail!("--install supports only ios and android"),
	};
	// 値なしの `--device` は、対話できれば 1 台でも一覧を出す。
	let ask = requested == Some("") && crate::install::interactive();
	let requested = requested.filter(|name| !name.is_empty());
	let index = match requested {
		Some(wanted) => devices
			.iter()
			.position(|d| d.id == wanted || d.name.eq_ignore_ascii_case(wanted))
			.with_context(|| format!("\"{wanted}\" is not a connected device"))?,
		None if devices.len() == 1 && !ask => 0,
		None => {
			ensure!(
				!devices.is_empty(),
				"No device is connected. Connect it with a cable, unlock it, and turn on Developer Mode (iOS) or USB debugging (Android)"
			);
			ensure!(
				crate::install::interactive(),
				"Several devices are connected. Choose one with --device"
			);
			let labels: Vec<String> = devices
				.iter()
				.map(|d| format!("{} ({})", d.name, d.id))
				.collect();

			crate::language::select(&crate::i18n::tr("Choose a device"), &labels, 0)?
				.context("No device was chosen")?
		}
	};
	let mut device = devices.swap_remove(index);

	if platform == Platform::Android {
		device.abi = Some(android_abi(&device.id)?);
	}

	Ok(device)
}

/// ペアリング済みで、今つながる iPhone と iPad。
fn ios_devices() -> Result<Vec<Device>> {
	let work = tempfile::tempdir()?;
	let file = work.path().join("devices.json");

	run(Command::new("xcrun")
		.args(["devicectl", "list", "devices", "--json-output"])
		.arg(&file))?;
	let list: Value = serde_json::from_slice(&fs::read(&file)?)?;

	Ok(list["result"]["devices"]
		.as_array()
		.into_iter()
		.flatten()
		.filter(|device| {
			let connection = &device["connectionProperties"];

			device["hardwareProperties"]["platform"] == "iOS"
				&& connection["pairingState"] == "paired"
				&& connection["tunnelState"] != "unavailable"
		})
		.filter_map(|device| {
			Some(Device {
				id: device["hardwareProperties"]["udid"].as_str()?.to_owned(),
				name: device["deviceProperties"]["name"].as_str()?.to_owned(),
				abi: None,
			})
		})
		.collect())
}

/// adb の場所。
fn adb() -> Result<PathBuf> {
	let path = android_home()
		.context("Set ANDROID_HOME")?
		.join("platform-tools")
		.join(format!("adb{}", std::env::consts::EXE_SUFFIX));

	ensure!(
		path.is_file(),
		"{} does not exist. Check ruvo doctor android",
		path.display()
	);
	Ok(path)
}

/// USB か無線でつないだ Android の実機。仮想端末は、指定したときだけ含める。
fn android_devices(requested: Option<&str>) -> Result<Vec<Device>> {
	let list = run(Command::new(adb()?).args(["devices", "-l"]))?;

	Ok(list
		.lines()
		.skip(1)
		.filter_map(|line| {
			let mut fields = line.split_whitespace();
			let id = fields.next()?;

			// 許可していない端末 (unauthorized) と offline は使えない。
			if fields.next()? != "device" || (id.starts_with("emulator-") && requested != Some(id))
			{
				return None;
			}

			let name = fields
				.find_map(|field| field.strip_prefix("model:"))
				.unwrap_or(id);

			Some(Device {
				id: id.to_owned(),
				name: name.to_owned(),
				abi: None,
			})
		})
		.collect())
}

/// 実機の CPU。配布版は、この CPU 向けに作る。
fn android_abi(serial: &str) -> Result<Abi> {
	let abi =
		run(Command::new(adb()?).args(["-s", serial, "shell", "getprop", "ro.product.cpu.abi"]))?;

	match abi.as_str() {
		"arm64-v8a" => Ok(Abi::Arm64),
		"x86_64" => Ok(Abi::X86_64),
		other => bail!("The device CPU {other} is not supported"),
	}
}

impl Device {
	/// `output` の配布版を入れて開く。開けなくても、入っていれば成功にする。
	pub fn install(&self, output: &Path, identifier: &str) -> Result<()> {
		eprintln!("Installing on {}", self.name);

		let opened = if self.abi.is_some() {
			let adb = adb()?;

			run(Command::new(&adb)
				.args(["-s", &self.id, "install", "-r"])
				.arg(output.join("Ruvo.apk")))?;
			run(Command::new(&adb).args([
				"-s",
				&self.id,
				"shell",
				"monkey",
				"-p",
				identifier,
				"-c",
				"android.intent.category.LAUNCHER",
				"1",
			]))
		} else {
			run(Command::new("xcrun")
				.args([
					"devicectl",
					"device",
					"install",
					"app",
					"--device",
					&self.id,
				])
				.arg(output.join("Ruvo.app")))?;
			run(Command::new("xcrun").args([
				"devicectl",
				"device",
				"process",
				"launch",
				"--terminate-existing",
				"--device",
				&self.id,
				identifier,
			]))
		};

		if let Err(error) = opened {
			eprintln!("The app was installed but could not be opened. Open it on the device");
			eprintln!("{error:#}");
		}

		Ok(())
	}
}

/// 道具を実行し、前後の空白を除いた出力を返す。失敗は道具の出力を添える。
fn run(command: &mut Command) -> Result<String> {
	let name = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {name}"))?;

	ensure!(
		result.status.success(),
		"{name} failed. {}{}",
		String::from_utf8_lossy(&result.stdout).trim(),
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}
