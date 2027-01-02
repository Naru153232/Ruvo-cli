//! Android のアップロード鍵をそろえ、AAB を Google Play に送る。
//!
//! 鍵の指定がなければ、アプリごとの鍵を `RUVO_HOME/signing/<appId>` に一度だけ作る。
//! Google Play には、本人が用意するサービスアカウントの JSON で送る。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use ruvo_android_package::AndroidSdk;

use super::{ask, recall, remember, write_private};
use crate::cache::ruvo_home;
use crate::config::Config;

/// 生成した鍵の名前。
const ALIAS: &str = "upload";

/// Google Play Developer API を呼ぶ 1 ファイルの Java。JDK だけで動く。
const UPLOADER: &str = include_str!("PlayUpload.java");

/// このアプリの鍵を置くフォルダー。
fn folder(app: &str) -> Result<PathBuf> {
	Ok(ruvo_home()?.join("signing").join(app))
}

/// keytool を、合言葉を環境変数で渡して実行する。
fn keytool(sdk: &AndroidSdk, password: &str, args: &[&str], keystore: &Path) -> Result<bool> {
	Ok(Command::new(sdk.java_tool("keytool"))
		.args(args)
		.arg("-keystore")
		.arg(keystore)
		.args(["-storepass:env", "RUVO_STORE_PASSWORD"])
		.env("RUVO_STORE_PASSWORD", password)
		.stdin(Stdio::null())
		.stdout(Stdio::null())
		.status()
		.context("Cannot run keytool. Install a JDK")?
		.success())
}

/// 指定のないアプリの鍵を返す。初めてなら作る。戻り値は鍵の場所、名前、合言葉。
pub fn generated(app: &str) -> Result<(PathBuf, String, String)> {
	let folder = folder(app)?;
	let keystore = folder.join("upload.jks");
	let saved = folder.join("password");

	if keystore.is_file() {
		let password = fs::read_to_string(&saved)
			.with_context(|| format!("Cannot open {}", saved.display()))?;

		return Ok((keystore, ALIAS.to_owned(), password));
	}

	let mut bytes = [0u8; 24];

	getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("{error}"))?;
	let password: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();

	// 鍵より先に合言葉を残し、途中で止まっても開けない鍵を作らない。
	write_private(&saved, password.as_bytes())?;
	let sdk = AndroidSdk::find()?;

	ensure!(
		keytool(
			&sdk,
			&password,
			&[
				"-genkeypair",
				"-alias",
				ALIAS,
				"-keyalg",
				"RSA",
				"-keysize",
				"2048",
				"-validity",
				"10000",
				"-dname",
				"CN=Ruvo Upload",
			],
			&keystore,
		)?,
		"keytool could not create the upload key"
	);
	eprintln!("Created a new upload key. Back up this folder, because updates need the same key:");
	eprintln!("{}", folder.display());
	Ok((keystore, ALIAS.to_owned(), password))
}

/// 自分の鍵の合言葉。環境変数がなければ一度だけ尋ね、開けることを確かめて覚える。
pub fn password(app: &str, keystore: &Path, alias: &str, interactive: bool) -> Result<String> {
	let saved = folder(app)?.join("keystore-password");
	let sdk = AndroidSdk::find()?;
	let opens = |password: &str| -> Result<bool> {
		keytool(&sdk, password, &["-list", "-alias", alias], keystore)
	};

	if let Ok(password) = fs::read_to_string(&saved)
		&& opens(&password)?
	{
		return Ok(password);
	}

	ensure!(
		interactive,
		"Set the keystore password in the environment variable RUVO_ANDROID_KEYSTORE_PASSWORD"
	);
	eprintln!("Enter the keystore password:");
	let password = console::Term::stderr().read_secure_line()?;

	ensure!(
		opens(&password)?,
		"Cannot open the keystore with this password"
	);
	write_private(&saved, password.as_bytes())?;
	Ok(password)
}

/// Google Play のサービスアカウントの JSON の場所。
pub fn service_account(root: &Path, config: &Config, interactive: bool) -> Result<PathBuf> {
	let given = env::var("RUVO_PLAY_SERVICE_ACCOUNT")
		.ok()
		.or_else(|| config.signing.android.service_account.clone())
		.filter(|text| !text.is_empty())
		.or_else(|| recall("playServiceAccount"));
	let path = match given {
		Some(path) => path,
		None => {
			ensure!(
				interactive,
				"Set signing.android.serviceAccount in ruvo.config.ts to submit to Google Play"
			);
			ask("Enter the path of the Google Play service account JSON file:")?
		}
	};
	let path = crate::signing::file(root, &path)?;

	remember(
		"playServiceAccount",
		path.to_str().context("The path is not UTF-8")?,
	)?;
	Ok(path)
}

/// AAB を指定のトラックに送る。
pub fn upload(account: &Path, package: &str, aab: &Path, track: &str) -> Result<()> {
	let sdk = AndroidSdk::find()?;
	let work = tempfile::tempdir()?;
	let source = work.path().join("PlayUpload.java");

	fs::write(&source, UPLOADER)?;
	let status = Command::new(sdk.java_tool("java"))
		.arg(&source)
		.arg(account)
		.arg(package)
		.arg(aab)
		.arg(track)
		.status()
		.context("Cannot run java. Install a JDK")?;

	ensure!(
		status.success(),
		"Upload failed. The app must first be created in Play Console, and the service account needs release permission"
	);
	Ok(())
}
