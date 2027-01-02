//! macOS と iOS の配布版に、アプリのアイコンと起動画面を入れる。
//!
//! 画像の変換は OS 付属の `sips`、iOS の起動画面の素材は Xcode の `actool` を使う。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::branding::{Branding, Splash};

/// iOS のアイコンのファイル名と一辺の画素数。
const IOS_ICONS: [(&str, u32); 4] = [
	("AppIcon60x60@2x.png", 120),
	("AppIcon60x60@3x.png", 180),
	("AppIcon76x76@2x~ipad.png", 152),
	("AppIcon83.5x83.5@2x~ipad.png", 167),
];

/// 署名の前に素材を置き、Info.plist から参照させる。指定がなければ何も変えない。
pub(super) fn add(
	branding: &Branding,
	app: &Path,
	resources: &Path,
	plist: &Path,
	macos: bool,
	device: bool,
) -> Result<()> {
	// App Store へ送る版は、アイコンも起動画面も一つの素材カタログにまとめる。
	if device {
		return ios_catalog(branding, app, plist);
	}

	if let Some(icon) = &branding.icon {
		if macos {
			mac_icon(icon, resources, plist)?;
		} else {
			ios_icon(icon, &branding.alternates, app, plist)?;
		}
	}

	// macOS のアプリには起動画面がない。
	if let Some(splash) = &branding.splash
		&& !macos
	{
		ios_splash(splash, app, plist)?;
	}

	Ok(())
}

/// 指定の大きさにした正方形の PNG を作る。
fn resize(from: &Path, to: &Path, size: u32) -> Result<()> {
	let size = size.to_string();

	run(Command::new("sips")
		.args(["-z", &size, &size])
		.arg(from)
		.arg("--out")
		.arg(to))
}

/// Dock と Finder に表示する icns を作る。
fn mac_icon(icon: &Path, resources: &Path, plist: &Path) -> Result<()> {
	let work = tempfile::tempdir()?;
	let large = work.path().join("icon.png");

	// icns に変換できる大きさは決まっているので、先にそろえる。
	resize(icon, &large, 1024)?;
	run(Command::new("sips")
		.args(["-s", "format", "icns"])
		.arg(&large)
		.arg("--out")
		.arg(resources.join("AppIcon.icns")))?;
	// `plutil -json` は文字列だけの値を受け付けないので、ここは -string を使う。
	run(Command::new("plutil")
		.args(["-replace", "CFBundleIconFile", "-string", "AppIcon"])
		.arg(plist))
}

/// iPhone と iPad のホーム画面に使う大きさをそろえる。
fn ios_icon(icon: &Path, alternates: &[(String, PathBuf)], app: &Path, plist: &Path) -> Result<()> {
	for (name, size) in IOS_ICONS {
		resize(icon, &app.join(name), size)?;
	}

	let mut other_phone = serde_json::Map::new();
	let mut other_pad = serde_json::Map::new();

	for (alternate, file) in alternates {
		let prefix = format!("Alternate_{alternate}");

		for (name, size) in IOS_ICONS {
			resize(file, &app.join(name.replace("AppIcon", &prefix)), size)?;
		}

		let files = |sizes: &[&str]| {
			let names: Vec<String> = sizes.iter().map(|size| format!("{prefix}{size}")).collect();

			json!({"CFBundleIconFiles": names})
		};

		other_phone.insert(alternate.clone(), files(&["60x60"]));
		other_pad.insert(alternate.clone(), files(&["60x60", "76x76", "83.5x83.5"]));
	}

	let mut phone = json!({"CFBundlePrimaryIcon": {"CFBundleIconFiles": ["AppIcon60x60"]}});
	let mut pad = json!({
		"CFBundlePrimaryIcon": {"CFBundleIconFiles": ["AppIcon60x60", "AppIcon76x76", "AppIcon83.5x83.5"]}
	});

	if !alternates.is_empty() {
		phone["CFBundleAlternateIcons"] = other_phone.into();
		pad["CFBundleAlternateIcons"] = other_pad.into();
	}

	set(plist, "CFBundleIcons", &phone)?;
	set(plist, "CFBundleIcons~ipad", &pad)
}

/// シミュレーター向けの起動画面を作る。
fn ios_splash(splash: &Splash, app: &Path, plist: &Path) -> Result<()> {
	let work = tempfile::tempdir()?;
	let catalog = new_catalog(work.path())?;
	let screen = splash_assets(splash, &catalog)?;

	run(&mut actool(&catalog, app, "iphonesimulator"))?;
	ensure!(
		app.join("Assets.car").is_file(),
		"Cannot create the launch screen assets"
	);
	set(plist, "UILaunchScreen", &screen)
}

/// 大文字小文字を区別しないディスクでも、別名 appicon が既定の画像を上書きしないようにする。
fn primary_icon_name(alternates: &[(String, PathBuf)]) -> &'static str {
	if alternates
		.iter()
		.any(|(name, _)| name.eq_ignore_ascii_case("AppIcon"))
	{
		// 別名にはハイフンを使えない。
		"Ruvo-Primary"
	} else {
		"AppIcon"
	}
}

/// 実機向けのアイコンと起動画面を作る。App Store が求める大きさは actool が 1 枚から作る。
fn ios_catalog(branding: &Branding, app: &Path, plist: &Path) -> Result<()> {
	let icon = branding.icon.as_ref().context("icon is missing")?;
	let work = tempfile::tempdir()?;
	let catalog = new_catalog(work.path())?;
	let primary = primary_icon_name(&branding.alternates);

	app_icon_set(&catalog, primary, icon)?;

	for (name, file) in &branding.alternates {
		app_icon_set(&catalog, name, file)?;
	}

	let screen = branding
		.splash
		.as_ref()
		.map(|splash| splash_assets(splash, &catalog))
		.transpose()?;
	let partial = work.path().join("partial.plist");

	let mut command = actool(&catalog, app, "iphoneos");

	for (name, _) in &branding.alternates {
		command.args(["--alternate-app-icon", name]);
	}

	run(command
		.args(["--app-icon", primary, "--output-partial-info-plist"])
		.arg(&partial))?;
	ensure!(
		app.join("Assets.car").is_file(),
		"Cannot create the icon assets"
	);
	run(Command::new("/usr/libexec/PlistBuddy")
		.arg("-c")
		.arg(format!("Merge \"{}\"", partial.display()))
		.arg(plist))?;
	run(Command::new("plutil")
		.args(["-replace", "CFBundleIconName", "-string", primary])
		.arg(plist))?;

	if let Some(screen) = screen {
		set(plist, "UILaunchScreen", &screen)?;
	}

	Ok(())
}

/// App Store 向けの、1024 画素の画像 1 枚のアイコンを素材カタログに加える。
fn app_icon_set(catalog: &Path, name: &str, icon: &Path) -> Result<()> {
	let header = fs::read(icon)?;

	// PNG の色の形式 4 と 6 は透過を持ち、App Store が受け付けない。
	ensure!(
		!matches!(header.get(25), Some(4 | 6)),
		"The iOS --release icon must be a PNG without transparency"
	);
	let folder = catalog.join(format!("{name}.appiconset"));

	write_contents(
		&folder,
		&json!({
			"images": [{
				"idiom": "universal", "platform": "ios", "size": "1024x1024", "filename": "icon.png",
			}],
			"info": {"author": "xcode", "version": 1},
		}),
	)?;
	resize(icon, &folder.join("icon.png"), 1024)
}

/// 空の素材カタログを作る。
fn new_catalog(work: &Path) -> Result<PathBuf> {
	let catalog = work.join("Assets.xcassets");

	write_contents(
		&catalog,
		&json!({"info": {"author": "xcode", "version": 1}}),
	)?;
	Ok(catalog)
}

/// 背景色と画像を素材カタログに加え、起動画面の指定を返す。
fn splash_assets(splash: &Splash, catalog: &Path) -> Result<Value> {
	let info = json!({"author": "xcode", "version": 1});
	let part = |start: usize| format!("0x{}", &splash.color[start..start + 2]);

	write_contents(
		&catalog.join("RuvoSplash.colorset"),
		&json!({
			"colors": [{"idiom": "universal", "color": {
				"color-space": "srgb",
				"components": {"red": part(1), "green": part(3), "blue": part(5), "alpha": "1.000"},
			}}],
			"info": info,
		}),
	)?;

	let mut screen = json!({"UIColorName": "RuvoSplash"});

	if let Some(image) = &splash.image {
		let set = catalog.join("RuvoSplashImage.imageset");

		write_contents(
			&set,
			&json!({
				"images": [{"idiom": "universal", "filename": "image.png", "scale": "3x"}],
				"info": info,
			}),
		)?;
		// アイコンは 120 ポイント (3 倍で 360 画素) にして中央に置く。
		if splash.from_icon {
			resize(image, &set.join("image.png"), 360)?;
		} else {
			fs::copy(image, set.join("image.png"))?;
		}

		screen["UIImageName"] = json!("RuvoSplashImage");
	}

	Ok(screen)
}

/// 素材カタログを変換する `actool` を作る。
fn actool(catalog: &Path, app: &Path, platform: &str) -> Command {
	let mut command = Command::new("xcrun");

	command
		.arg("actool")
		.arg(catalog)
		.arg("--compile")
		.arg(app)
		.args(["--platform", platform])
		.args(["--target-device", "iphone", "--target-device", "ipad"])
		.args(["--minimum-deployment-target", "15.0"]);
	command
}

/// 素材カタログの 1 つのフォルダと、その説明を書く。
fn write_contents(folder: &Path, value: &Value) -> Result<()> {
	fs::create_dir_all(folder)?;
	fs::write(folder.join("Contents.json"), value.to_string())?;
	Ok(())
}

/// Info.plist の 1 項目を置き換える。
fn set(plist: &Path, key: &str, value: &Value) -> Result<()> {
	run(Command::new("plutil")
		.args(["-replace", key, "-json", &value.to_string()])
		.arg(plist))
}

/// 道具を実行し、失敗したら出力を示す。
fn run(command: &mut Command) -> Result<()> {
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
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 同じフォルダを使う場合だけ、既定の素材名を変えて別名を保つ。
	#[test]
	fn primary_icon_avoids_alternate_name() {
		let icons = [("appicon".to_owned(), PathBuf::from("night.png"))];

		assert_eq!(primary_icon_name(&[]), "AppIcon");
		assert!(!primary_icon_name(&icons).eq_ignore_ascii_case(&icons[0].0));
	}
}
