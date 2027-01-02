//! Android の配布版に入れるアイコンと起動画面のリソースを書き出す。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::branding::{Branding, Splash};

/// 起動画面を指定したときに使うテーマの親。マニフェストの標準の指定と同じ。
const PARENT: &str = "@android:style/Theme.Material.Light.NoActionBar";

/// 切り替えに使った別名が更新でなくなったときに、既定の入口を復旧する。
const ICON_RECEIVER: &str = r#"<receiver
			android:name="dev.ruvo.shell.IconReceiver"
			android:exported="false">
			<intent-filter>
				<action android:name="android.intent.action.MY_PACKAGE_REPLACED" />
			</intent-filter>
		</receiver>"#;

/// 指定があるものだけをリソースにして、マニフェストから参照させる。
pub(super) fn apply(branding: &Branding, res: &Path, manifest: &mut String) -> Result<()> {
	if let Some(icon) = &branding.icon {
		copy(icon, &res.join("drawable-nodpi"), "ruvo_icon.png")?;
		*manifest = manifest.replace(
			"android:allowBackup=\"false\"",
			"android:icon=\"@drawable/ruvo_icon\"\n\t\tandroid:allowBackup=\"false\"",
		);
	}

	if !branding.alternates.is_empty() {
		add_aliases(&branding.alternates, res, manifest)?;
	}

	if let Some(splash) = &branding.splash {
		write_splash(splash, res)?;
		*manifest = manifest.replace(
			&format!("android:theme=\"{PARENT}\""),
			"android:theme=\"@style/RuvoTheme\"",
		);
	}

	Ok(())
}

/// 起動の入口をアイコンごとの別名に移し、アプリが有効にする別名を選べるようにする。
fn add_aliases(
	alternates: &[(String, std::path::PathBuf)],
	res: &Path,
	manifest: &mut String,
) -> Result<()> {
	let start = manifest
		.find("android:name=\"dev.ruvo.shell.MainActivity\"")
		.context("The manifest has no main activity")?;
	// 最初の intent-filter がランチャーの指定。
	let filter = start
		+ manifest[start..]
			.find("<intent-filter>")
			.context("The manifest has no launcher")?;
	let end = filter
		+ manifest[filter..]
			.find("</intent-filter>")
			.context("The manifest has no launcher")?
		+ "</intent-filter>".len();
	let launcher = manifest[filter..end].to_owned();

	manifest.replace_range(filter..end, "");
	let alias = |name: &str, icon: &str, enabled: bool| {
		format!(
			"<activity-alias android:name=\"dev.ruvo.shell.{name}\" \
			 android:targetActivity=\"dev.ruvo.shell.MainActivity\" \
			 android:icon=\"@drawable/{icon}\" android:enabled=\"{enabled}\" \
			 android:exported=\"true\">{launcher}</activity-alias>\n\t\t"
		)
	};
	let mut aliases = alias("IconDefault", "ruvo_icon", true);

	for (name, file) in alternates {
		let icon = format!("ruvo_icon_{name}");

		copy(file, &res.join("drawable-nodpi"), &format!("{icon}.png"))?;
		aliases.push_str(&alias(&format!("IconAlias_{name}"), &icon, false));
	}

	aliases.push_str(ICON_RECEIVER);
	let after = start
		+ manifest[start..]
			.find("</activity>")
			.context("The manifest has no main activity")?
		+ "</activity>".len();

	manifest.insert_str(after, &format!("\n\t\t{aliases}"));
	Ok(())
}

/// Android 12 より前は窓の背景、12 以降は OS の起動画面の属性で表示する。
fn write_splash(splash: &Splash, res: &Path) -> Result<()> {
	let mut layers = "<item android:drawable=\"@color/ruvo_splash\"/>".to_owned();
	let background = "<item name=\"android:windowBackground\">@drawable/ruvo_splash</item>";
	let mut modern = format!(
		"{background}<item name=\"android:windowSplashScreenBackground\">@color/ruvo_splash</item>"
	);

	if let Some(image) = &splash.image {
		copy(image, &res.join("drawable-xxhdpi"), "ruvo_splash_image.png")?;
		// アイコンを流用するときは、画面からはみ出ないように大きさを指定する。
		let size = if splash.from_icon {
			" android:width=\"120dp\" android:height=\"120dp\" android:gravity=\"center\""
		} else {
			""
		};

		layers.push_str(&format!(
			"<item{size}><bitmap android:src=\"@drawable/ruvo_splash_image\" android:gravity=\"center\"/></item>"
		));
		modern.push_str(
			"<item name=\"android:windowSplashScreenAnimatedIcon\">@drawable/ruvo_splash_image</item>",
		);
	}

	write(
		&res.join("drawable"),
		"ruvo_splash.xml",
		&format!(
			"<layer-list xmlns:android=\"http://schemas.android.com/apk/res/android\">{layers}</layer-list>"
		),
	)?;
	write(
		&res.join("values"),
		"ruvo.xml",
		&format!(
			"<resources><color name=\"ruvo_splash\">{}</color><style name=\"RuvoTheme\" parent=\"{PARENT}\">{background}</style></resources>",
			splash.color
		),
	)?;
	write(
		&res.join("values-v31"),
		"ruvo.xml",
		&format!(
			"<resources><style name=\"RuvoTheme\" parent=\"{PARENT}\">{modern}</style></resources>"
		),
	)
}

/// リソースのフォルダを作って画像を置く。
fn copy(from: &Path, folder: &Path, name: &str) -> Result<()> {
	fs::create_dir_all(folder)?;
	fs::copy(from, folder.join(name))?;
	Ok(())
}

/// リソースのフォルダを作って XML を書く。
fn write(folder: &Path, name: &str, body: &str) -> Result<()> {
	fs::create_dir_all(folder)?;
	fs::write(folder.join(name), body)?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// ランチャーの指定は別名だけに残り、元の画面はリンクの指定を保つ。
	#[test]
	fn moves_the_launcher_to_aliases() {
		let dir = tempfile::tempdir().unwrap();
		let icon = dir.path().join("a.png");

		fs::write(&icon, b"png").unwrap();
		let mut manifest =
			include_str!("../../../../ruvo-shell-android/packaged/AndroidManifest.xml").to_owned();

		add_aliases(&[("dark".to_owned(), icon)], dir.path(), &mut manifest).unwrap();
		let default = manifest
			.split('>')
			.find(|tag| tag.contains("dev.ruvo.shell.IconDefault"))
			.unwrap();

		assert!(default.contains(r#"android:enabled="true""#));
		assert_eq!(
			manifest.matches("android.intent.category.LAUNCHER").count(),
			2
		);
		assert!(manifest.find("<!-- RUVO_LINKS -->") < manifest.find("<activity-alias"));
		assert!(
			dir.path()
				.join("drawable-nodpi/ruvo_icon_dark.png")
				.is_file()
		);
	}

	/// 別名のある配布版に限り、通知の有無とは独立して更新を受け取る。
	#[test]
	fn restores_icons_independently_of_notifications() {
		let dir = tempfile::tempdir().unwrap();
		let icon = dir.path().join("icon.png");
		let xml = include_str!("../../../../ruvo-shell-android/packaged/AndroidManifest.xml");

		fs::write(&icon, b"png").unwrap();
		for receiver in ["", super::super::NOTIFICATION_RECEIVER] {
			for aliases in [false, true] {
				let mut manifest = xml.replace("<!-- RUVO_NOTIFICATION_RECEIVER -->", receiver);
				let mut branding = Branding {
					icon: Some(icon.clone()),
					..Default::default()
				};

				if aliases {
					branding.alternates.push(("dark".to_owned(), icon.clone()));
				}

				apply(&branding, dir.path(), &mut manifest).unwrap();
				assert_eq!(manifest.contains("dev.ruvo.shell.IconReceiver"), aliases);
				assert_eq!(
					manifest
						.matches("android.intent.action.MY_PACKAGE_REPLACED")
						.count(),
					usize::from(aliases) + usize::from(!receiver.is_empty())
				);
			}
		}
	}
}
