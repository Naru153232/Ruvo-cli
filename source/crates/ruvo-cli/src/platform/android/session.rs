//! Android 開発用 APK と、端末からローカルの CLI へ接続するトンネルの寿命を管理する。

use std::io::Write;
use std::net::SocketAddrV4;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::emulator::Device;
use crate::platform::App;

use ruvo_android_package::{ACTIVITY, APPLICATION_ID as ID, DEV_CONFIG_PATH as SETTINGS};
const SAVE: &str =
	"run-as dev.ruvo.shell sh -c 'umask 077 && mkdir -p files && cat > files/ruvo-dev.json'";

/// インストールしたアプリとこのセッションで追加した reverse だけを後始末する。
struct AndroidSession {
	device: Device,
	port: String,
	last_check: Instant,
	missing: u8,
}

/// ローカルにバインドされた CLI の WebSocket だけを転送対象にする。
fn port(url: &str) -> Result<String> {
	let address: SocketAddrV4 = url
		.strip_prefix("ws://")
		.context("Invalid development URL")?
		.parse()?;

	ensure!(
		address.ip().is_loopback() && address.port() != 0,
		"The destination is not local"
	);
	Ok(format!("tcp:{}", address.port()))
}

/// APK を更新し、アプリ専用ファイルへ接続設定を書いてから一度だけ起動する。
pub fn launch(
	device: Device,
	apk: &Path,
	url: &str,
	token: &str,
	scope: &str,
) -> Result<Box<dyn App>> {
	let endpoint = port(url)?;
	let installed = device.command().args(["install", "-r"]).arg(apk).output()?;

	ensure!(
		installed.status.success(),
		"Cannot install the APK. {} {}",
		String::from_utf8_lossy(&installed.stdout).trim(),
		String::from_utf8_lossy(&installed.stderr).trim()
	);
	device.read(&["shell", "am", "force-stop", ID])?;
	// 開発用アプリは全プロジェクトで共用するので、前に許した位置などを引き継がない。
	for permission in [
		"ACCESS_COARSE_LOCATION",
		"READ_CONTACTS",
		"WRITE_CONTACTS",
		"READ_CALENDAR",
		"WRITE_CALENDAR",
	] {
		let permission = format!("android.permission.{permission}");

		device.read(&["shell", "pm", "revoke", ID, &permission])?;
		// 拒否の記録も消す。古い端末にはこの命令がないので、失敗は無視する。
		let _ = device.read(&[
			"shell",
			"pm",
			"clear-permission-flags",
			ID,
			&permission,
			"user-set",
			"user-fixed",
		]);
	}

	device.read(&["reverse", "--no-rebind", &endpoint, &endpoint])?;
	let session = AndroidSession {
		device,
		port: endpoint,
		last_check: Instant::now(),
		missing: 0,
	};

	session.configure(url, token, scope)?;
	let status = session
		.device
		.read(&["shell", "am", "start", "-W", "-n", ACTIVITY])?;

	ensure!(
		!status.contains("Error:") && status.contains("Status: ok"),
		"Failed to launch on Android. {status}"
	);
	Ok(Box::new(session))
}

impl AndroidSession {
	/// トークンは標準入力だけに渡し、ログ、コマンド引数、環境変数に残さない。
	fn configure(&self, url: &str, token: &str, scope: &str) -> Result<()> {
		let json = serde_json::to_vec(
			&serde_json::json!({"url":url, "token":token, "storageScope":scope}),
		)?;
		let mut process = self
			.device
			.command()
			.args(["shell", "-T", SAVE])
			.stdin(Stdio::piped())
			.stdout(Stdio::null())
			.stderr(Stdio::null())
			.spawn()?;
		let result = process
			.stdin
			.take()
			.context("adb has no standard input")?
			.write_all(&json);
		let status = process.wait()?;

		result.context("Could not send the connection settings to the virtual device")?;
		ensure!(
			status.success(),
			"Cannot write the connection settings to the development APK"
		);
		Ok(())
	}
}

impl App for AndroidSession {
	/// バックグラウンド中の通信断とプロセスの終了を区別する。
	fn exited(&mut self) -> Result<Option<ExitStatus>> {
		if self.last_check.elapsed() < Duration::from_secs(3) {
			return Ok(None);
		}

		self.last_check = Instant::now();
		let output = self
			.device
			.command()
			.args(["shell", "pidof", ID])
			.output()?;

		if output.status.success() && !output.stdout.is_empty() {
			self.missing = 0;
		} else {
			self.missing += 1;
			ensure!(
				self.missing < 2,
				"The Android app exited or the device disconnected"
			);
		}

		Ok(None)
	}
}

impl Drop for AndroidSession {
	/// 起動途中の失敗でも、一時ファイルと当該ポートの転送を残さない。
	fn drop(&mut self) {
		let _ = self.device.read(&["shell", "am", "force-stop", ID]);
		let _ = self
			.device
			.read(&["shell", "run-as", ID, "rm", "-f", SETTINGS]);
		let _ = self.device.read(&["reverse", "--remove", &self.port]);
	}
}

/// 模擬 adb を使い、設定の渡し方と、起動失敗時にも実行する終了処理を確認する。
#[cfg(all(test, unix))]
#[test]
fn configure_and_cleanup() {
	use std::fs;
	use std::os::unix::fs::PermissionsExt;

	for fail in [false, true] {
		let tmp = tempfile::tempdir().unwrap();
		let adb = tmp.path().join("adb");
		let body = r#"#!/bin/sh
# 端末に触れずコマンドの引数と標準入力だけを記録する。
base=$(dirname "$0")
echo "$*" >> "$base/log"
case "$*" in
	*'shell -T'*) cat > "$base/config" ;;
	*'am start'*) if [ -f "$base/fail" ]; then exit 1; fi; echo 'Status: ok' ;;
esac
"#;

		fs::write(&adb, body).unwrap();
		fs::set_permissions(&adb, fs::Permissions::from_mode(0o700)).unwrap();

		if fail {
			fs::write(tmp.path().join("fail"), "").unwrap();
		}

		let device = super::emulator::test_device(adb);
		let session = launch(
			device,
			Path::new("Ruvo.apk"),
			"ws://127.0.0.1:4123",
			"sample-value",
			&"a".repeat(64),
		);

		assert_eq!(session.is_err(), fail);
		drop(session);
		let log = fs::read_to_string(tmp.path().join("log")).unwrap();

		assert!(!log.contains("sample-value"));
		assert!(
			log.lines()
				.all(|line| line.starts_with("-s emulator-5554 "))
		);
		assert!(log.contains("reverse --no-rebind tcp:4123 tcp:4123"));
		assert!(log.contains("run-as dev.ruvo.shell rm -f files/ruvo-dev.json"));
		assert!(log.ends_with("reverse --remove tcp:4123\n"));
		let config: serde_json::Value =
			serde_json::from_slice(&fs::read(tmp.path().join("config")).unwrap()).unwrap();

		assert_eq!(config["token"], "sample-value");
		assert_eq!(config["storageScope"], "a".repeat(64));
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 外部ホストや不正なポートへの転送を禁止する。
	#[test]
	fn reverse_only_for_local_server() {
		assert_eq!(port("ws://127.0.0.1:3010").unwrap(), "tcp:3010");

		for bad in [
			"ws://192.0.2.1:1234",
			"ws://127.0.0.1:0",
			"ws://127.0.0.1:3/path",
			"https://127.0.0.1:42",
		] {
			assert!(port(bad).is_err());
		}
	}
}
