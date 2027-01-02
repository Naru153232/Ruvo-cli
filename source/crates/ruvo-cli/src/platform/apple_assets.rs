//! macOS と iOS の配布版に、アプリのアイコンと起動画面を入れる。
//!
//! 画像の変換は OS 付属の `sips`、iOS の起動画面には Xcode の `actool` と `ibtool` を使う。

use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::branding::{Branding, Splash};
use crate::package::CompiledApp;

/// 素材カタログと起動画面の両方に、本体と同じ対象を渡す。
fn ios_options<'a>(data: &'a CompiledApp) -> Vec<&'a str> {
	let minimum = data
		.info_plist
		.get("MinimumOSVersion")
		.and_then(Value::as_str)
		.unwrap_or("15.0");
	let family = data
		.info_plist
		.get("UIDeviceFamily")
		.and_then(Value::as_array);
	let mut options = vec!["--minimum-deployment-target", minimum];
	for (number, name) in [(1, "iphone"), (2, "ipad")] {
		if family.is_none_or(|ids| ids.iter().any(|id| id.as_u64() == Some(number))) {
			options.extend(["--target-device", name]);
		}
	}
	options
}

/// iOS のアイコンのファイル名と一辺の画素数。
const IOS_ICONS: [(&str, u32); 4] = [
	("AppIcon60x60@2x.png", 120),
	("AppIcon60x60@3x.png", 180),
	("AppIcon76x76@2x~ipad.png", 152),
	("AppIcon83.5x83.5@2x~ipad.png", 167),
];

/// 署名の前に素材を置き、Info.plist から参照させる。指定がなければ何も変えない。
pub(super) fn add(
	data: &CompiledApp,
	app: &Path,
	resources: &Path,
	plist: &Path,
	macos: bool,
	device: bool,
) -> Result<()> {
	let branding = &data.branding;
	// App Store へ送る版は、アイコンも起動画面も一つの素材カタログにまとめる。
	if device {
		return ios_catalog(branding, app, plist, &ios_options(data));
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
		ios_splash(splash, app, plist, &ios_options(data))?;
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
fn ios_splash(splash: &Splash, app: &Path, plist: &Path, options: &[&str]) -> Result<()> {
	let work = tempfile::tempdir()?;
	let catalog = new_catalog(work.path())?;
	let screen = splash_assets(splash, &catalog)?;

	run(&mut actool(&catalog, app, "iphonesimulator", options))?;
	ensure!(
		app.join("Assets.car").is_file(),
		"Cannot create the launch screen assets"
	);
	screen.install(app, plist, work.path(), "iphonesimulator", options)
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
fn ios_catalog(branding: &Branding, app: &Path, plist: &Path, options: &[&str]) -> Result<()> {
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

	let mut command = actool(&catalog, app, "iphoneos", options);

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
		screen.install(app, plist, work.path(), "iphoneos", options)?;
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

/// 起動画面に流用するアイコンの一辺。3 倍の解像度で 120 ポイント。
const SPLASH_ICON_PIXELS: u32 = 360;

/// 以前の起動画面と同じ名前で別の素材を参照しないよう、色と画像に共通の識別子を作る。
/// 入力の場所や変換時のメタデータに左右されないよう、縮小前の PNG と変換条件を使う。
fn splash_id(splash: &Splash) -> Result<String> {
	let mut hash = Sha256::new();
	hash.update(splash.color.to_ascii_uppercase());
	if let Some(image) = &splash.image {
		let resize_to = if splash.from_icon {
			SPLASH_ICON_PIXELS
		} else {
			0
		};
		hash.update(resize_to.to_le_bytes());
		std::io::copy(&mut fs::File::open(image)?, &mut hash)?;
	}

	let mut id = format!("{:x}", hash.finalize());
	id.truncate(24);
	Ok(id)
}

/// 色だけなら plist を使い、画像を置くときは寸法と配置を Storyboard に記録する。
enum LaunchScreen {
	Color(String),
	Storyboard { name: String, source: String },
}

impl LaunchScreen {
	/// 素材カタログの変換が終わったら、対応する起動画面を署名前に組み込む。
	fn install(
		self,
		app: &Path,
		plist: &Path,
		work: &Path,
		sdk: &str,
		options: &[&str],
	) -> Result<()> {
		let (name, source) = match self {
			Self::Color(color) => {
				return set(plist, "UILaunchScreen", &json!({ "UIColorName": color }));
			}
			Self::Storyboard { name, source } => (name, source),
		};
		let input = work.join(format!("{name}.storyboard"));
		let compiled = app.join(format!("{name}.storyboardc"));
		fs::write(&input, source)?;
		run(Command::new("xcrun")
			.args(["--sdk", sdk, "ibtool", "--errors", "--warnings"])
			.args(options)
			.arg("--compile")
			.arg(&compiled)
			.arg(input))?;
		ensure!(
			compiled.join("Info.plist").is_file(),
			"Cannot compile the launch storyboard"
		);

		// ホストの空の辞書を残すと、画像なしの起動画面も同時に指定される。
		run(Command::new("plutil")
			.args(["-remove", "UILaunchScreen"])
			.arg(plist))?;
		run(Command::new("plutil")
			.args(["-replace", "UILaunchStoryboardName", "-string", &name])
			.arg(plist))
	}
}

/// 素材名は CLI が作ったものだけを使う。PNG の実寸から 3 倍解像度での表示寸法を決める。
fn storyboard(id: &str, image: &str, color: &str, rgb: &str, png: &Path) -> Result<LaunchScreen> {
	let mut decoder = png::Decoder::new(BufReader::new(fs::File::open(png)?));
	let info = decoder.read_header_info()?;
	let width = f64::from(info.width) / 3.0;
	let height = f64::from(info.height) / 3.0;
	let part = |at: usize| u8::from_str_radix(&rgb[at..at + 2], 16).map(|v| f64::from(v) / 255.0);
	let source = format!(
		include_str!("launch_screen.xml"),
		image = image,
		color = color,
		width = width,
		height = height,
		left = (393.0 - width) / 2.0,
		top = (852.0 - height) / 2.0,
		red = part(1)?,
		green = part(3)?,
		blue = part(5)?,
	);
	Ok(LaunchScreen::Storyboard {
		name: format!("RuvoLaunch-{id}"),
		source,
	})
}

/// 背景色と画像を素材カタログに加え、起動画面の指定を返す。
fn splash_assets(splash: &Splash, catalog: &Path) -> Result<LaunchScreen> {
	let info = json!({"author": "xcode", "version": 1});
	let id = splash_id(splash)?;
	let color_name = format!("RuvoSplash-{id}");
	let part = |start: usize| format!("0x{}", &splash.color[start..start + 2]);

	write_contents(
		&catalog.join(format!("{color_name}.colorset")),
		&json!({
			"colors": [{"idiom": "universal", "color": {
				"color-space": "srgb",
				"components": {"red": part(1), "green": part(3), "blue": part(5), "alpha": "1.000"},
			}}],
			"info": info,
		}),
	)?;

	if let Some(image) = &splash.image {
		let image_name = format!("RuvoSplashImage-{id}");
		let set = catalog.join(format!("{image_name}.imageset"));

		write_contents(
			&set,
			&json!({
				"images": [{"idiom": "universal", "filename": "image.png", "scale": "3x"}],
				"info": info,
			}),
		)?;
		if splash.from_icon {
			resize(image, &set.join("image.png"), SPLASH_ICON_PIXELS)?;
		} else {
			fs::copy(image, set.join("image.png"))?;
		}

		return storyboard(
			&id,
			&image_name,
			&color_name,
			&splash.color,
			&set.join("image.png"),
		);
	}

	Ok(LaunchScreen::Color(color_name))
}

/// 素材カタログを変換する `actool` を作る。
fn actool(catalog: &Path, app: &Path, platform: &str, options: &[&str]) -> Command {
	let mut command = Command::new("xcrun");

	command
		.arg("actool")
		.arg(catalog)
		.arg("--compile")
		.arg(app)
		.args(["--platform", platform])
		.args(options);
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
