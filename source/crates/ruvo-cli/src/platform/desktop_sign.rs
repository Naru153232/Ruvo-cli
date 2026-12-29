//! 指定された証明書で、macOS と Windows の配布物を署名し直す。
//!
//! 鍵は OS のキーチェーンと証明書ストアから使い、合言葉は扱わない。公証は行わない。

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::signing::DesktopSigning;

/// 署名の日時を証明する公開サーバー。証明書の期限が切れた後も署名を確かめられる。
const TIMESTAMP_SERVER: &str = "http://timestamp.digicert.com";

/// Info.plist の利用目的と、hardened runtime で同じ機能を使うための権限。
const ENTITLEMENTS: [(&str, &str); 6] = [
	(
		"NSCameraUsageDescription",
		"com.apple.security.device.camera",
	),
	(
		"NSMicrophoneUsageDescription",
		"com.apple.security.device.audio-input",
	),
	(
		"NSLocationUsageDescription",
		"com.apple.security.personal-information.location",
	),
	(
		"NSContactsUsageDescription",
		"com.apple.security.personal-information.addressbook",
	),
	(
		"NSCalendarsUsageDescription",
		"com.apple.security.personal-information.calendars",
	),
	(
		"NSPhotoLibraryUsageDescription",
		"com.apple.security.personal-information.photos-library",
	),
];

/// 組み立て済みの出力フォルダーを署名する。
pub(crate) fn sign_desktop(signing: &DesktopSigning, staging: &Path) -> Result<()> {
	match signing {
		DesktopSigning::Macos(identity) => macos(&staging.join("Ruvo.app"), identity),
		DesktopSigning::Windows(thumbprint) => windows(staging, thumbprint),
	}
}

/// 内側のライブラリと拡張機能を先に署名し、最後にアプリを署名する。
fn macos(app: &Path, identity: &str) -> Result<()> {
	for folder in ["Contents/Frameworks", "Contents/PlugIns"] {
		let folder = app.join(folder);

		if !folder.is_dir() {
			continue;
		}

		for entry in fs::read_dir(folder)? {
			// 拡張機能のサンドボックスの権限は、そのまま残す。
			codesign(
				identity,
				&["--preserve-metadata=entitlements"],
				&entry?.path(),
			)?;
		}
	}

	let work = tempfile::tempdir()?;
	let entitlements = work.path().join("app.entitlements");

	fs::write(
		&entitlements,
		app_entitlements(&app.join("Contents/Info.plist"))?,
	)?;
	let mut option = OsString::from("--entitlements=");

	option.push(&entitlements);
	codesign(identity, &[option], app)?;
	run(Command::new("codesign")
		.args(["--verify", "--strict"])
		.arg(app))
}

/// 公証に必要な hardened runtime と日時の証明を付ける。
fn codesign(identity: &str, extra: &[impl AsRef<std::ffi::OsStr>], path: &Path) -> Result<()> {
	run(Command::new("codesign")
		.args([
			"--force",
			"--options",
			"runtime",
			"--timestamp",
			"--sign",
			identity,
		])
		.args(extra)
		.arg(path))
}

/// JavaScriptCore の JIT と、利用目的の文がある機能だけを許可する。
fn app_entitlements(plist: &Path) -> Result<String> {
	let output = Command::new("plutil")
		.args(["-convert", "json", "-o", "-"])
		.arg(plist)
		.output()
		.context("Cannot run plutil")?;

	ensure!(output.status.success(), "Cannot read Info.plist");
	let info: serde_json::Value = serde_json::from_slice(&output.stdout)?;
	let keys: String = std::iter::once("com.apple.security.cs.allow-jit")
		.chain(
			ENTITLEMENTS
				.iter()
				.filter(|(usage, _)| info.get(usage).is_some())
				.map(|(_, entitlement)| *entitlement),
		)
		.map(|key| format!("\t<key>{key}</key><true/>\n"))
		.collect();

	Ok(format!(
		"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\n{keys}</dict></plist>\n"
	))
}

/// 実行ファイルと、アプリのネイティブコードのライブラリを署名する。
fn windows(folder: &Path, thumbprint: &str) -> Result<()> {
	let tool =
		env::var_os("RUVO_SIGNTOOL").map_or_else(|| PathBuf::from("signtool"), PathBuf::from);
	let files = ["Ruvo.exe", ruvo_protocol::NATIVE_LIBRARY]
		.map(|name| folder.join(name))
		.into_iter()
		.filter(|path| path.is_file());

	run(Command::new(tool)
		.args(["sign", "/sha1", thumbprint, "/fd", "SHA256"])
		.args(["/tr", TIMESTAMP_SERVER, "/td", "SHA256"])
		.args(files))
}

/// 署名の道具を実行し、失敗の理由を伝える。
fn run(command: &mut Command) -> Result<()> {
	let program = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {program}"))?;

	ensure!(
		result.status.success(),
		"{program} failed. {}{}",
		String::from_utf8_lossy(&result.stdout).trim(),
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(())
}
