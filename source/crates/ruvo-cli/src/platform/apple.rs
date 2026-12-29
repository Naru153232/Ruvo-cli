//! macOS と iOS シミュレーター用のローカルアプリを作成して署名する。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

/// 実行ファイルとメタデータをホスト別の場所に入れる。署名鍵の登録は不要。
pub(super) fn bundle(source: &Path, release_dir: &Path, package: &str) -> Result<PathBuf> {
	let app = release_dir.join("Ruvo.app");

	if app.try_exists()? {
		fs::remove_dir_all(&app)?;
	}

	let (contents, bin) = if package == "ruvo-shell-macos" {
		(app.join("Contents"), app.join("Contents/MacOS"))
	} else {
		(app.clone(), app.clone())
	};

	fs::create_dir_all(&bin)?;
	fs::copy(release_dir.join(package), bin.join(package))
		.context("There is no built executable")?;
	let plist = source.join("crates").join(package).join("Info.plist");

	fs::copy(&plist, contents.join("Info.plist"))
		.with_context(|| format!("{} does not exist", plist.display()))?;
	sign(&app)?;
	Ok(app)
}

/// この Mac での動作確認用にアドホック署名し、バンドル全体を検証する。
pub(crate) fn sign(app: &Path) -> Result<()> {
	for args in [
		&["--force", "--sign", "-"][..],
		&["--verify", "--strict"][..],
	] {
		let result = Command::new("codesign")
			.args(args)
			.arg(app)
			.output()
			.context("Cannot run codesign")?;

		ensure!(
			result.status.success(),
			"codesign failed. {}",
			String::from_utf8_lossy(&result.stderr).trim()
		);
	}

	Ok(())
}

/// アプリごとに変える Info.plist の値を並べる。
///
/// 利用目的の文は、許可の画面に OS が表示する。機能を使わないアプリには足さない。
fn settings(data: &crate::package::CompiledApp, macos: bool) -> Vec<(&'static str, String)> {
	let mut values = vec![
		("CFBundleIdentifier", data.identifier.to_owned()),
		("CFBundleShortVersionString", data.version.to_owned()),
		("CFBundleVersion", data.build_number.to_string()),
		("CFBundleName", data.name.to_owned()),
		("CFBundleDisplayName", data.name.to_owned()),
	];

	values.extend(super::permissions::apple(data, macos));

	values
}

/// リンクのスキームを Info.plist に登録する。
///
/// Apple の OS はスキームだけでアプリを選ぶ。それより後ろの接頭辞は、アプリの Router が調べる。
fn register_links(plist: &Path, data: &crate::package::CompiledApp) -> Result<()> {
	if data.links.is_empty() {
		return Ok(());
	}

	let types = serde_json::json!([{
		"CFBundleTypeRole": "Viewer",
		"CFBundleURLName": data.identifier,
		"CFBundleURLSchemes": crate::links::schemes(data.links),
	}]);
	let result = Command::new("plutil")
		.args(["-replace", "CFBundleURLTypes", "-json", &types.to_string()])
		.arg(plist)
		.output()
		.context("Cannot run plutil")?;

	ensure!(
		result.status.success(),
		"Cannot set CFBundleURLTypes in Info.plist"
	);
	Ok(())
}

/// 開発用アプリとは別の識別子を割り当て、リソース追加後に署名し直す。
pub(super) fn package(
	source: &Path,
	artifact: &Path,
	staging: &Path,
	data: &crate::package::CompiledApp,
	macos: bool,
	device: bool,
) -> Result<()> {
	fs::create_dir(staging)?;
	let app = staging.join("Ruvo.app");

	crate::cache::copy_artifact(artifact, &app)?;
	let (contents, resources) = if macos {
		(app.join("Contents"), app.join("Contents/Resources"))
	} else {
		(app.clone(), app.clone())
	};
	let plist = contents.join("Info.plist");

	for (key, value) in settings(data, macos) {
		let result = Command::new("plutil")
			.args(["-replace", key, "-string", &value])
			.arg(&plist)
			.output()
			.context("Cannot run plutil")?;

		ensure!(result.status.success(), "Cannot set {key} in Info.plist");
	}

	// 開発用アプリのための説明を、使わない配布版に残さない。
	for (key, used) in [
		(super::permissions::FACE_ID, data.biometrics),
		(super::permissions::LOCATION_IOS, data.location),
	] {
		if macos || used {
			continue;
		}

		let removed = Command::new("plutil")
			.args(["-remove", key])
			.arg(&plist)
			.output()
			.context("Cannot run plutil")?;

		ensure!(
			removed.status.success(),
			"Cannot remove {key} from Info.plist"
		);
	}

	register_links(&plist, data)?;
	data.write(&resources)?;
	super::apple_assets::add(&data.branding, &app, &resources, &plist, macos, device)?;
	super::apple_native::add(source, data, &app, &plist, macos, device)?;
	super::apple_widgets::add(source, data, &app, &plist, macos, device)?;
	// iOS シミュレーター用は、キーチェーンの保存先をアプリごとに分ける。
	if !macos && !device {
		identify(&app.join("ruvo-shell-ios"), data.identifier)?;
	}

	sign(&app)
}

/// 実行ファイルに埋め込んだ開発用の権限を、アプリの識別子のものに置き換える。署名より前に行う。
fn identify(executable: &Path, identifier: &str) -> Result<()> {
	let entitlements = |identifier: &str| {
		ruvo_protocol::simulator_entitlements(identifier)
			.with_context(|| format!("The app identifier is too long: {identifier}"))
	};
	let (from, to) = (entitlements("dev.ruvo.shell")?, entitlements(identifier)?);
	let mut bytes = fs::read(executable).context("There is no built executable")?;
	// CPU ごとの複数の中身を持つ実行ファイルにも備えて、すべて置き換える。
	let found: Vec<usize> = bytes
		.windows(from.len())
		.enumerate()
		.filter_map(|(start, window)| (window == from).then_some(start))
		.collect();

	ensure!(
		!found.is_empty(),
		"The iOS Simulator host has no entitlements to replace"
	);

	for start in found {
		bytes[start..start + to.len()].copy_from_slice(&to);
	}

	fs::write(executable, bytes).context("Cannot write the executable")?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 埋め込みの権限は、長さを変えずにアプリの識別子へ置き換える。なければ失敗にする。
	#[test]
	fn identifies_the_simulator_executable() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("host");
		let embed = |identifier| {
			let mut bytes = b"before".to_vec();

			bytes.extend(ruvo_protocol::simulator_entitlements(identifier).unwrap());
			bytes.extend(b"after");
			bytes
		};

		fs::write(&path, embed("dev.ruvo.shell")).unwrap();
		identify(&path, "com.example.app").unwrap();
		assert_eq!(fs::read(&path).unwrap(), embed("com.example.app"));
		assert!(identify(&path, "com.example.other").is_err());
		assert!(identify(&path, &"a".repeat(2000)).is_err());
	}

	/// カメラか位置を使う iOS と macOS の配布版だけに、利用目的の文を足す。
	#[test]
	fn explains_only_the_used_permissions() {
		let keys = |camera, location, macos| {
			let app = crate::package::CompiledApp {
				name: "旅の一枚",
				version: "1.0.0",
				identifier: "com.example.app",
				links: &[],
				js: String::new(),
				minify: true,
				debug: false,
				notifications: false,
				location,
				camera,
				network: false,
				clipboard: false,
				biometrics: false,
				audio: false,
				video: false,
				native: Default::default(),
				code: None,
				info_plist: &Default::default(),
				allow_http: false,
				messages: &Default::default(),
				widgets: &[],
				uses_permissions: &[],
				web: &Default::default(),
				build_number: 1,
				orientation: None,
				meta_data: &Default::default(),
				resources: Vec::new(),
				branding: Default::default(),
			};
			let values = settings(&app, macos);

			assert!(values.iter().all(|(_, value)| !value.is_empty()));
			values.into_iter().map(|(key, _)| key).collect::<Vec<_>>()
		};
		let base = keys(false, false, false);

		assert!(!base.iter().any(|key| key.ends_with("UsageDescription")));

		for macos in [true, false] {
			assert_eq!(
				keys(true, false, macos).last(),
				Some(&"NSCameraUsageDescription")
			);
		}

		assert_eq!(
			keys(false, true, true).last(),
			Some(&"NSLocationUsageDescription")
		);
		assert_eq!(
			keys(false, true, false).last(),
			Some(&"NSLocationWhenInUseUsageDescription")
		);
	}
}
