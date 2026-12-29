//! iOS シミュレーターと Android 仮想端末を列挙し、起動時と同じ候補を表示する。

use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use crate::doctor::android_home;
use crate::platform::Platform;

/// Xcode が返す端末のうち使用可能な iOS の端末。
pub struct Simulator {
	pub id: String,
	pub name: String,
	pub booted: bool,
	pub version: Vec<u32>,
}

/// 端末固有のランタイム識別子はバージョン比較の対象から外す。
pub fn ios_devices(list: &Value) -> Result<Vec<Simulator>> {
	let mut rows = Vec::new();

	for (runtime, devices) in list["devices"]
		.as_object()
		.context("Unexpected device list format")?
	{
		let Some((_, suffix)) = runtime.split_once("SimRuntime.iOS-") else {
			continue;
		};
		let version: Vec<u32> = suffix
			.split('-')
			.map_while(|part| part.parse().ok())
			.collect();

		for device in devices.as_array().into_iter().flatten() {
			if device["isAvailable"] == false {
				continue;
			}

			if let (Some(id), Some(name)) = (device["udid"].as_str(), device["name"].as_str()) {
				rows.push(Simulator {
					id: id.to_string(),
					name: name.to_string(),
					booted: device["state"] == "Booted",
					version: version.clone(),
				});
			}
		}
	}

	rows.sort_by(|a, b| (b.booted, &b.version).cmp(&(a.booted, &a.version)));
	Ok(rows)
}

/// Xcode のシミュレーター一覧を取得する。端末の起動、停止、インストールは行わない。
pub fn simulators() -> Result<Vec<Simulator>> {
	let result = Command::new("xcrun")
		.args(["simctl", "list", "devices", "available", "--json"])
		.output()
		.context("Listing iOS devices requires macOS and Xcode")?;

	ensure!(
		result.status.success(),
		"simctl failed. Check with ruvo doctor ios"
	);
	ios_devices(&serde_json::from_slice(&result.stdout)?)
}

/// Android SDK から AVD 名を取得する。接続済みの実機にはアクセスしない。
pub fn avd_names() -> Result<Vec<String>> {
	let sdk = android_home().context("Set ANDROID_HOME")?;
	let binary = if cfg!(windows) {
		"emulator.exe"
	} else {
		"emulator"
	};
	let output = Command::new(sdk.join("emulator").join(binary))
		.arg("-list-avds")
		.output()
		.context("Android Emulator not found")?;

	ensure!(
		output.status.success(),
		"Cannot list Android virtual devices"
	);
	Ok(String::from_utf8(output.stdout)?
		.lines()
		.map(str::trim)
		.filter(|name| !name.is_empty())
		.map(String::from)
		.collect())
}

/// iOS のバージョンを表示用に整形する。
fn row(simulator: Simulator) -> Value {
	let version = version(&simulator.version);

	json!({"platform":"ios","name":simulator.name,"id":simulator.id,
		"kind":"simulator","booted":simulator.booted,"version":version})
}

/// 値なしの `--device` で、一覧から選んだ端末の指定を返す。iOS は UDID、Android は AVD 名。
pub fn choose(platforms: &[Platform]) -> Result<String> {
	let mobile: Vec<Platform> = platforms
		.iter()
		.copied()
		.filter(|platform| matches!(platform, Platform::Ios | Platform::Android))
		.collect();
	let &[platform] = mobile.as_slice() else {
		bail!(
			"To choose from a list, give one of ios or android in an interactive terminal. Check the names with ruvo devices"
		);
	};

	ensure!(
		crate::install::interactive(),
		"To choose from a list, give one of ios or android in an interactive terminal. Check the names with ruvo devices"
	);

	let devices: Vec<(String, String)> = if platform == Platform::Ios {
		simulators()?
			.into_iter()
			.map(|device| {
				let label = format!(
					"{} (iOS {}){}",
					device.name,
					version(&device.version),
					if device.booted { " *" } else { "" }
				);

				(label, device.id)
			})
			.collect()
	} else {
		avd_names()?
			.into_iter()
			.map(|name| (name.clone(), name))
			.collect()
	};

	ensure!(
		!devices.is_empty(),
		"No virtual devices. Add one in Xcode or Android Studio."
	);

	let labels: Vec<String> = devices.iter().map(|(label, _)| label.clone()).collect();
	let index = crate::language::select(&crate::i18n::tr("Choose a device"), &labels, 0)?
		.context("No device was chosen")?;

	Ok(devices[index].1.clone())
}

/// iOS のバージョンを表示用にする。
fn version(parts: &[u32]) -> String {
	parts
		.iter()
		.map(u32::to_string)
		.collect::<Vec<_>>()
		.join(".")
}

/// プラットフォームを省略した場合は利用できる仮想端末をすべて表示する。
pub fn list(platform: Option<Platform>, machine: bool) -> Result<()> {
	let mut rows: Vec<Value> = Vec::new();
	let targets = match platform {
		None => vec![Platform::Ios, Platform::Android],
		Some(target) => vec![target],
	};

	for target in targets {
		let result: Result<Vec<Value>> = match target {
			Platform::Ios => simulators().map(|s| s.into_iter().map(row).collect()),
			Platform::Android => avd_names().map(|names| {
				names
					.into_iter()
					.map(|name| json!({"platform":"android","name":name,"id":name,"kind":"avd"}))
					.collect()
			}),
			_ => bail!("devices takes ios or android"),
		};

		match result {
			Ok(devices) => rows.extend(devices),
			Err(error) if platform.is_none() => eprintln!("{}: {error}", target.name()),
			Err(error) => return Err(error),
		}
	}

	if machine {
		println!("{}", Value::Array(rows));
	} else if rows.is_empty() {
		println!("No virtual devices. Add one in Xcode or Android Studio.");
	} else {
		for device in rows {
			let os = device["platform"].as_str().unwrap_or_default();
			let name = device["name"].as_str().unwrap_or_default();
			let version = device["version"].as_str().unwrap_or_default();
			let id = device["id"].as_str().unwrap_or_default();
			let active = if device["booted"] == true {
				" (booting)"
			} else {
				""
			};

			println!("{os} {version}\t{name}{active}\t{id}");
		}
	}

	Ok(())
}
