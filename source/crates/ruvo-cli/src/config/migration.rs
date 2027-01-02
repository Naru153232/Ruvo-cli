//! 設定の移行は、元の設定と変更後の設定がともに有効な場合だけ行う。

use super::{CONFIG_FILE, Config, Context, Path, Result, ensure, fs};
use std::io::Write;
use tempfile::NamedTempFile;

/// 開発中の通常起動では自動で整える。CI や固定指定では書き換えない。
pub(crate) fn migrate_at_start(root: &Path, frozen: bool) -> Result<()> {
	if !frozen
		&& !["CI", "RUVO_NO_UPDATE", "RUVO_NO_INSTALL"]
			.iter()
			.any(|key| std::env::var_os(key).is_some())
	{
		migrate(root, true, false)?;
	}
	Ok(())
}

/// 設定を実行せず、変更が必要な場合だけ検証して置き換える。通常の check は案内だけを出す。
pub(crate) fn migrate(root: &Path, apply: bool, json: bool) -> Result<bool> {
	let Some(source) = Config::read_source(root)? else {
		return Ok(false);
	};
	let context = || format!("Check the settings in {}", root.join(CONFIG_FILE).display());
	let Some(updated) = ruvo_compiler::migrate_config(&source).with_context(context)? else {
		return Ok(false);
	};
	Config::parse_for(&source, None).with_context(context)?;
	if apply {
		Config::parse_for(&updated, None).with_context(context)?;
		replace(root, &source, &updated)?;
		if !json {
			eprintln!("Updated ruvo.config.ts to use platform sections");
		}
	} else if !json {
		eprintln!("Run ruvo check --fix to migrate ruvo.config.ts");
	}
	Ok(true)
}

/// 同じディレクトリに書いてから入れ替える。読み取り専用のファイルや途中の編集を上書きしない。
fn replace(root: &Path, source: &str, updated: &str) -> Result<()> {
	let path = root.join(CONFIG_FILE);
	let meta = fs::symlink_metadata(&path)?;
	ensure!(meta.is_file(), "{CONFIG_FILE} must be a regular file");
	ensure!(
		!meta.permissions().readonly(),
		"ruvo.config.ts is read-only"
	);
	let mut file = NamedTempFile::new_in(root)?;
	file.write_all(updated.as_bytes())?;
	file.as_file().set_permissions(meta.permissions())?;
	file.as_file().sync_all()?;
	ensure!(
		Config::read_source(root)?.as_deref() == Some(source),
		"ruvo.config.ts changed while migrating. Try again"
	);
	file.persist(path)?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::platform::Platform;
	use ruvo_compiler::{MAX_CONFIG_BYTES, parse_config};

	/// 既存の部分指定は共通値より優先し、置換される項目と重ねる項目を区別する。
	#[test]
	fn platform_overrides_and_source_are_preserved() {
		let source = r##"// test
import { defineConfig } from "ruvo/config";
export default defineConfig({
  name: "a://b",
  'appId': 'com.acme.demo',
  signing: /* old */ { ios: { teamId: "OLDTEAM001", appleId: "team@example.com" } },
  infoPlist: { A: true, B: ["one", /* kept */ "two"] },
  alternateIcons: { light: "light.png" },
  splash: { image: "splash.png" },
  permissions: { location: "approximate", messages: { camera: "共通" } },
  links: ["demo://links"],
  publicEnv: [ "RUVO_PUBLIC_LABEL" ],
  secretEnv: ["LABEL"],
  ios: {
    appId: "com.acme.other", signing: { teamId: "OTHER00001" },
    permissions: { camera: "専用" }, infoPlist: { A: false },
    alternateIcons: { dark: "dark.png" }, splash: { backgroundColor: "#112233" },
  },
  // trailing note
}); // end
"##
		.replace('\n', "\r\n");
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let path = root.join(CONFIG_FILE);
		fs::write(&path, &source).unwrap();
		assert!(migrate(root, false, true).unwrap());
		assert_eq!(fs::read_to_string(&path).unwrap(), source);
		assert!(migrate(root, true, true).unwrap());
		let updated = fs::read_to_string(&path).unwrap();
		for note in [
			"// test",
			"/* old */",
			"/* kept */",
			"// trailing note",
			"// end",
			"// teamId: \"OLDTEAM001\"",
			"a://b",
		] {
			assert!(updated.contains(note), "{note} in {updated}");
		}
		assert!(!updated.replace("\r\n", "").contains('\n'));
		assert!(!migrate(root, true, true).unwrap());
		let parsed = parse_config(&updated).unwrap();
		assert!(parsed.get("appId").is_none() && parsed.get("signing").is_none());
		assert_eq!(parsed["permissions"]["location"], "approximate");
		assert_eq!(parsed["ios"]["signing"]["appleId"], "team@example.com");
		assert_eq!(parsed["ios"]["signing"]["teamId"], "OTHER00001");
		assert_eq!(parsed["ios"]["permissions"]["camera"], "専用");
		assert_eq!(parsed["macos"]["permissions"]["camera"], "共通");
		assert_eq!(parsed["ios"]["infoPlist"]["A"], false);
		assert_eq!(parsed["macos"]["infoPlist"]["A"], true);
		assert_eq!(parsed["ios"]["infoPlist"]["B"][1], "two");
		for platform in [
			Platform::Ios,
			Platform::Macos,
			Platform::Windows,
			Platform::Android,
			Platform::Linux,
		] {
			let before = Config::parse_for(&source, Some(platform)).unwrap();
			let after = Config::parse_for(&updated, Some(platform)).unwrap();
			assert_eq!(before.app_id, after.app_id);
			assert_eq!(before.public_env, after.public_env);
			assert_eq!(before.secret_env, after.secret_env);
			if matches!(platform, Platform::Ios | Platform::Android) {
				assert_eq!(before.alternate_icons, after.alternate_icons);
				assert_eq!(before.splash.unwrap().image, after.splash.unwrap().image);
			}
		}
	}

	/// 未登録の名前を .env から公開しない。新たな配布先へ ID を強制しない。
	#[test]
	fn empty_lists_do_not_infer_environment_variables() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let path = root.join(CONFIG_FILE);
		assert!(!migrate(root, true, true).unwrap());
		assert!(!path.exists());
		fs::write(root.join(".env"), "RUVO_PUBLIC_UNUSED=dummy\nOTHER=dummy").unwrap();
		fs::write(
			&path,
			"export default {platforms:['ios'],ios:{appId:'com.demo.test'},links:['demo://page']}",
		)
		.unwrap();
		migrate_at_start(root, true).unwrap();
		assert!(!fs::read_to_string(&path).unwrap().contains("publicEnv"));
		assert!(migrate(root, true, true).unwrap());
		let updated = fs::read_to_string(&path).unwrap();
		assert!(!updated.contains("dummy"));
		let parsed = parse_config(&updated).unwrap();
		assert_eq!(parsed["publicEnv"], serde_json::json!([]));
		assert_eq!(parsed["secretEnv"], serde_json::json!([]));
		assert!(
			Config::parse_for(
				"export default {platforms:['ios'],links:['demo://page']}",
				None
			)
			.is_err()
		);
	}

	/// 動的な式、未定義の項目、不正な公開名と書き換え中の編集を守る。
	#[test]
	fn invalid_and_edited_files_are_untouched() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let path = root.join(CONFIG_FILE);
		for bad in [
			"export default { appId: load() }",
			"export default { signing: { unknown: {} } }",
			"export default { publicEnv:['SECRET'] }",
			"export default { appId:'bad' }",
			"export default { name:'a', name:'b' }",
			"export default { ios: false }",
			&" ".repeat(MAX_CONFIG_BYTES + 1),
		] {
			fs::write(&path, bad).unwrap();
			assert!(migrate(root, true, true).is_err(), "{bad}");
			assert_eq!(fs::read_to_string(&path).unwrap(), bad);
		}
		fs::write(&path, "user edits").unwrap();
		assert!(replace(root, "old contents", "replacement").is_err());
		assert_eq!(fs::read_to_string(&path).unwrap(), "user edits");
	}

	/// 外部を指す設定は更新対象にせず、通常ファイルのモードを保つ。
	#[test]
	#[cfg(unix)]
	fn migration_respects_links_and_permissions() {
		use std::os::unix::fs::{PermissionsExt, symlink};
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let path = root.join(CONFIG_FILE);
		let external = root.join("linked.ts");
		let source = "export default {}";
		fs::write(&external, source).unwrap();
		symlink(&external, &path).unwrap();
		assert!(migrate(root, true, true).is_err());
		assert_eq!(fs::read_to_string(external).unwrap(), source);
		fs::remove_file(&path).unwrap();
		fs::write(&path, source).unwrap();
		fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
		assert!(migrate(root, true, true).is_err());
		fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
		assert!(migrate(root, true, true).unwrap());
		assert_eq!(
			fs::metadata(path).unwrap().permissions().mode() & 0o777,
			0o640
		);
	}
}
