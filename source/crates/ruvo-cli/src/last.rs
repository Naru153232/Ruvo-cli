//! 前回の `ruvo dev` の起動先と端末を、プロジェクトごとに `RUVO_HOME` に覚える。
//!
//! 主な機能
//! - 起動先を省略したときに、前回の起動先を使う
//! - `--device` で選んだ端末を、次の起動で使えるようにする
//!
//! 記録は便利のためだけに使うので、読み書きできなくても起動は止めない。

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::devices::simulators;
use crate::platform::{LaunchOptions, Platform};

/// 保存する内容。対象と端末は CLI で指定する名前のまま持つ。
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
	platforms: Vec<String>,
	devices: BTreeMap<String, String>,
}

/// 1 つのプロジェクトの記録。
pub struct Last {
	path: Option<PathBuf>,
	saved: Saved,
}

impl Last {
	/// 記録がない、壊れている、場所が分からない場合は空として扱う。
	pub fn load(home: Option<PathBuf>, root: &Path) -> Self {
		let path = home.zip(root.canonicalize().ok()).map(|(home, root)| {
			let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());

			home.join("last").join(format!("{digest:x}.json"))
		});
		let saved: Saved = path
			.as_ref()
			.and_then(|path| fs::read(path).ok())
			.and_then(|bytes| serde_json::from_slice(&bytes).ok())
			.unwrap_or_default();

		Self { path, saved }
	}

	/// 指定がないときだけ前回の起動先を返す。設定で除外した対象は使わない。
	pub fn platforms(&self, requested: Vec<Platform>, config: &Config) -> Vec<Platform> {
		if !requested.is_empty() {
			return requested;
		}

		let previous: Vec<Platform> = self
			.saved
			.platforms
			.iter()
			.filter_map(|name| <Platform as clap::ValueEnum>::from_str(name, false).ok())
			.filter(|platform| config.check_platform(*platform).is_ok())
			.collect();

		if !previous.is_empty() {
			let names: Vec<&str> = previous.iter().map(|platform| platform.name()).collect();

			eprintln!(
				"Using the previous target: {} (give one after ruvo dev to change it)",
				names.join(" ")
			);
		}

		previous
	}

	/// 前回の端末を起動の指定に渡す。`--device` があればそちらが優先される。
	pub fn apply(&self, options: &mut LaunchOptions) {
		options.previous_devices = self.saved.devices.clone();
	}

	/// 準備できた起動先と、指定された端末を保存する。画面なしの確認用は覚えない。
	pub fn save(&mut self, platforms: &[Platform], device: Option<&str>) {
		let platforms: Vec<Platform> = platforms
			.iter()
			.copied()
			.filter(|platform| *platform != Platform::Headless)
			.collect();

		if platforms.is_empty() {
			return;
		}

		self.saved.platforms = platforms
			.iter()
			.map(|platform| platform.name().to_string())
			.collect();

		if let Some(device) = device {
			for platform in &platforms {
				if remembers(*platform, device) {
					self.saved
						.devices
						.insert(platform.name().to_string(), device.to_string());
				}
			}
		}

		if let Err(error) = self.write() {
			eprintln!("Could not save the current target ({error:#})");
		}
	}

	/// 途中で止まっても壊れないように、別のファイルに書いてから入れ替える。
	fn write(&self) -> Result<()> {
		let Some(path) = &self.path else {
			return Ok(());
		};
		let parent = path.parent().context("There is no place to save")?;

		fs::create_dir_all(parent)?;

		let mut file = tempfile::NamedTempFile::new_in(parent)?;

		file.write_all(&serde_json::to_vec(&self.saved)?)?;
		file.persist(path)?;

		Ok(())
	}
}

/// 次の起動でも同じ端末を指す指定だけを覚える。
fn remembers(platform: Platform, device: &str) -> bool {
	match platform {
		// iOS は起動するまで名前を確かめないので、打ち間違いで前の記録を消さない。
		Platform::Ios => {
			simulators().is_ok_and(|list| list.iter().any(|d| d.id == device || d.name == device))
		}
		// エミュレーターの ID は起動順で変わり、別の AVD を指すことがある。
		Platform::Android => !device.starts_with("emulator-"),
		_ => false,
	}
}
