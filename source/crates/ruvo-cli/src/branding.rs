//! 配布版に入れるアプリのアイコンと起動画面を、設定から読み取って確かめる。
//!
//! 設定がなければ何も足さず、各 OS の標準のアイコンと空の起動画面のままにする。
//! アイコンだけを指定した場合は、起動画面の中央にアイコンを置く。

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::config::Config;
use crate::platform::Platform;

/// 読み込む画像の大きさの上限。
const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// アイコンに必要な一辺の画素数。
const MIN_ICON: u32 = 192;

/// 確かめ終えた素材。
#[derive(Debug, Default)]
pub struct Branding {
	pub icon: Option<PathBuf>,
	/// 切り替え用のアイコンの名前と場所。
	pub alternates: Vec<(String, PathBuf)>,
	pub splash: Option<Splash>,
}

/// 起動画面の内容。画像は 3 倍の解像度として中央に置く。
#[derive(Debug)]
pub struct Splash {
	pub image: Option<PathBuf>,
	/// `#RRGGBB` の形の背景色。
	pub color: String,
	/// 指定がなくアイコンを流用したか。大きな画像なので、小さくして置く。
	pub from_icon: bool,
}

impl Branding {
	/// ビルドを始める前に、画像の場所と形式、色の書き方を確かめる。
	pub fn resolve(root: &Path, config: &Config, platform: Platform) -> Result<Self> {
		let icon = match &config.icon {
			Some(file) => Some(icon_file(root, file)?),
			None => None,
		};

		// 自動移行しない CI などでは旧形式の共通欄にもモバイル専用の素材が残る。
		if !matches!(platform, Platform::Ios | Platform::Android) {
			return Ok(Self {
				icon,
				..Self::default()
			});
		}

		ensure!(
			icon.is_some() || config.alternate_icons.is_empty(),
			"alternateIcons needs icon as the default"
		);
		let alternates = config
			.alternate_icons
			.iter()
			.map(|(name, file)| Ok((name.clone(), icon_file(root, file)?)))
			.collect::<Result<_>>()?;
		let splash = match &config.splash {
			Some(splash) => {
				let image = match &splash.image {
					Some(file) => Some(png(root, file)?.0),
					None => None,
				};
				let color = splash
					.background_color
					.clone()
					.unwrap_or_else(|| "#FFFFFF".to_owned());
				let valid = color.strip_prefix('#').is_some_and(|hex| {
					hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
				});

				ensure!(valid, "splash.backgroundColor must be given as #RRGGBB");
				Some(Splash {
					image,
					color,
					from_icon: false,
				})
			}
			None => icon.clone().map(|image| Splash {
				image: Some(image),
				color: "#FFFFFF".to_owned(),
				from_icon: true,
			}),
		};

		Ok(Self {
			icon,
			alternates,
			splash,
		})
	}
}

/// アイコンにできる大きさの正方形の PNG か確かめる。
fn icon_file(root: &Path, file: &str) -> Result<PathBuf> {
	let (path, width, height) = png(root, file)?;

	ensure!(
		width == height && width >= MIN_ICON,
		"icon must be a square PNG at least {MIN_ICON} pixels on a side ({width} x {height})"
	);
	Ok(path)
}

/// プロジェクト内の PNG だけを受け付け、実体の場所と大きさを返す。
fn png(root: &Path, file: &str) -> Result<(PathBuf, u32, u32)> {
	let path = root
		.join(file)
		.canonicalize()
		.with_context(|| format!("Image {file} does not exist"))?;

	ensure!(
		path.starts_with(root) && path.is_file(),
		"Images must be files inside the project: {file}"
	);
	ensure!(
		path.metadata()?.len() <= MAX_BYTES,
		"Image {file} must be 10 MiB or smaller"
	);

	// 署名と、直後の IHDR にある幅と高さを読む。
	let mut header = [0; 24];

	fs::File::open(&path)?
		.read_exact(&mut header)
		.with_context(|| format!("Image {file} is not a PNG"))?;
	ensure!(
		header.starts_with(b"\x89PNG\r\n\x1a\n") && &header[12..16] == b"IHDR",
		"Image {file} is not a PNG"
	);

	let width = u32::from_be_bytes([header[16], header[17], header[18], header[19]]);
	let height = u32::from_be_bytes([header[20], header[21], header[22], header[23]]);

	Ok((path, width, height))
}

#[cfg(test)]
mod tests {
	use super::*;
	use Platform::{Android, Ios, Linux, Macos, Web, Windows};

	/// 共通欄に残ったモバイル素材は、利用する端末でのみ検査する。
	#[test]
	fn mobile_assets_are_checked_only_for_mobile_builds() -> Result<()> {
		let root = tempfile::tempdir()?;

		for text in [
			r#"{"alternateIcons":{"night":"missing.png"}}"#,
			r#"{"splash":{"image":"missing.png"}}"#,
		] {
			let config = serde_json::from_str(text)?;

			for platform in [Windows, Linux, Macos, Web] {
				let assets = Branding::resolve(root.path(), &config, platform)?;

				assert!(assets.alternates.is_empty());
				assert!(assets.splash.is_none());
			}
			for platform in [Android, Ios] {
				assert!(Branding::resolve(root.path(), &config, platform).is_err());
			}
		}
		Ok(())
	}
}
