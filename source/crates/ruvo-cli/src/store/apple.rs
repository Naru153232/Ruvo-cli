//! Apple のアカウントを決め、Xcode の自動署名で IPA の書き出しと送信を行う。
//!
//! 証明書、App ID、プロビジョニングプロファイルは Xcode (`-allowProvisioningUpdates`) が作る。
//! ログインは Xcode が保持するので、一度ログインすれば聞かれない。
//! App Store Connect の API キーを指定すると、ログインなしでも動く。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

use super::{ask, recall, remember};
use crate::config::Config;

/// App Store Connect の API キー。
#[derive(Debug, Clone)]
pub struct ApiKey {
	path: PathBuf,
	id: String,
	issuer: String,
}

/// 署名と送信に使うアカウント。
#[derive(Debug, Clone)]
pub struct Account {
	/// Apple Developer のチーム ID。
	pub team: String,
	key: Option<ApiKey>,
}

/// 環境変数を優先し、なければ設定の値を使う。
fn value(variable: &str, configured: &Option<String>) -> Option<String> {
	env::var(variable)
		.ok()
		.or_else(|| configured.clone())
		.filter(|text| !text.is_empty())
}

/// API キーは 3 つそろったときだけ使う。
fn api_key(root: &Path, config: &Config) -> Result<Option<ApiKey>> {
	let signing = &config.signing.ios;
	let path = value("RUVO_ASC_KEY_PATH", &signing.api_key);
	let id = value("RUVO_ASC_KEY_ID", &signing.api_key_id);
	let issuer = value("RUVO_ASC_ISSUER_ID", &signing.api_issuer_id);

	match (path, id, issuer) {
		(None, None, None) => Ok(None),
		(Some(path), Some(id), Some(issuer)) => {
			let path = crate::signing::file(root, &path)?;

			Ok(Some(ApiKey { path, id, issuer }))
		}
		_ => {
			bail!("An App Store Connect API key needs signing.ios.apiKey, apiKeyId and apiIssuerId")
		}
	}
}

/// チーム ID は大文字の英数字 10 桁。
fn valid_team(team: &str) -> bool {
	team.len() == 10
		&& team
			.bytes()
			.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// ストアに出すチーム。無料のアカウントは使えない。
pub fn account(root: &Path, config: &Config, interactive: bool) -> Result<Account> {
	choose_account(root, config, interactive, false)
}

/// 実機に直接入れるチーム。無料のアカウント (Personal Team) も選べる。
pub fn development_account(root: &Path, config: &Config, interactive: bool) -> Result<Account> {
	choose_account(root, config, interactive, true)
}

/// 指定、前回の値、Xcode のログインの順にチームを決める。
fn choose_account(root: &Path, config: &Config, interactive: bool, free: bool) -> Result<Account> {
	let key = api_key(root, config)?;
	let app = config.app_id.as_deref().unwrap_or_default();
	// 無料のチームをストア向けに使わないように、分けて覚える。
	let remembered = if free {
		format!("installTeam:{app}")
	} else {
		format!("appleTeam:{app}")
	};
	let email = value("RUVO_APPLE_ID", &config.signing.ios.apple_id);

	if let Some(team) = value("RUVO_APPLE_TEAM_ID", &config.signing.ios.team_id)
		.or_else(|| recall(&remembered))
		.or_else(|| recall(&format!("appleTeam:{app}")))
	{
		ensure!(
			valid_team(&team),
			"The Apple team ID must be 10 letters and digits"
		);
		return Ok(Account { team, key });
	}

	let email = email.or_else(|| recall("appleId"));
	let mut teams = xcode_teams(email.as_deref(), free);

	if teams.is_empty() && key.is_none() {
		ensure!(
			interactive,
			"Sign in to Xcode, or set signing.ios.teamId in ruvo.config.ts"
		);
		let email = match email {
			Some(email) => email,
			None => ask("Enter the email address of your Apple Developer account:")?,
		};

		remember("appleId", &email)?;
		// 合言葉と確認コードは Ruvo が扱わず、Xcode に入力する。
		let _ = Command::new("open").args(["-a", "Xcode"]).status();
		eprintln!("In Xcode, open Settings > Accounts and sign in. You only do this once");
		eprintln!("{email}");
		let _ = ask("Type ok after signing in:")?;

		teams = xcode_teams(Some(&email), free);
	}

	let team = match teams.len() {
		1 => teams.remove(0).0,
		0 => {
			ensure!(interactive, "Set signing.ios.teamId in ruvo.config.ts");
			ask("Enter your Apple team ID (developer.apple.com, Membership details):")?
		}
		_ => {
			ensure!(interactive, "Set signing.ios.teamId in ruvo.config.ts");

			for (index, (id, name)) in teams.iter().enumerate() {
				eprintln!("{}: {name} ({id})", index + 1);
			}

			let number: usize = ask("Enter the number of the team to use:")?
				.parse()
				.context("Enter a number from the list")?;

			teams
				.into_iter()
				.nth(number.wrapping_sub(1))
				.context("Enter a number from the list")?
				.0
		}
	};

	ensure!(
		valid_team(&team),
		"The Apple team ID must be 10 letters and digits"
	);
	remember(&remembered, &team)?;
	Ok(Account { team, key })
}

/// Xcode の設定から、チームの ID と名前を読む。`include_free` でなければ有料だけ。読めなければ空にする。
fn xcode_teams(email: Option<&str>, include_free: bool) -> Vec<(String, String)> {
	let Ok(work) = tempfile::tempdir() else {
		return Vec::new();
	};
	let settings = work.path().join("xcode.plist");

	if !Command::new("defaults")
		.args(["export", "com.apple.dt.Xcode"])
		.arg(&settings)
		.status()
		.is_ok_and(|status| status.success())
	{
		return Vec::new();
	}

	let mut teams: Vec<(String, String)> = Vec::new();

	// 版によって項目の名前が違う。
	for key in ["IDEProvisioningTeamByIdentifier", "IDEProvisioningTeams"] {
		let Some(accounts) = Command::new("plutil")
			.args(["-extract", key, "json", "-o", "-"])
			.arg(&settings)
			.output()
			.ok()
			.filter(|output| output.status.success())
			.and_then(|output| serde_json::from_slice::<Value>(&output.stdout).ok())
		else {
			continue;
		};
		let Some(accounts) = accounts.as_object() else {
			continue;
		};
		// メールアドレスで分かれた版は、指定のアカウントだけを見る。
		let chosen = email.and_then(|email| accounts.get(email));
		let lists: Vec<&Value> =
			chosen.map_or_else(|| accounts.values().collect(), |list| vec![list]);

		for team in lists.into_iter().filter_map(Value::as_array).flatten() {
			let text = |name: &str| team.get(name).and_then(Value::as_str).unwrap_or_default();
			let free = team
				.get("isFreeProvisioningTeam")
				.is_some_and(|value| value.as_bool() == Some(true) || value.as_i64() == Some(1));
			let id = text("teamID");

			if (include_free || !free)
				&& valid_team(id)
				&& !teams.iter().any(|(known, _)| known == id)
			{
				teams.push((id.to_owned(), text("teamName").to_owned()));
			}
		}
	}

	teams
}

/// `xcodebuild -exportArchive` の設定。`upload` なら App Store Connect に送る。
pub fn export_options(team: &str, upload: bool) -> String {
	let destination = if upload { "upload" } else { "export" };

	// 送るときは、使用済みのビルド番号を Xcode に繰り上げてもらう。
	format!(
		r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
	<key>method</key><string>app-store-connect</string>
	<key>destination</key><string>{destination}</string>
	<key>signingStyle</key><string>automatic</string>
	<key>teamID</key><string>{team}</string>
	<key>uploadSymbols</key><false/>
	<key>manageAppVersionAndBuildNumber</key><{upload}/>
</dict>
</plist>
"#
	)
}

impl Account {
	/// API キーがあれば、Xcode のログインの代わりに使う。
	pub fn authenticate(&self, command: &mut Command) {
		if let Some(key) = &self.key {
			command
				.arg("-authenticationKeyPath")
				.arg(&key.path)
				.args(["-authenticationKeyID", &key.id])
				.args(["-authenticationKeyIssuerID", &key.issuer]);
		}
	}

	/// アーカイブを署名し直して、書き出すか送る。
	pub fn export(&self, archive: &Path, options: &Path, output: &Path) -> Result<()> {
		let mut command = Command::new("xcodebuild");

		command
			.arg("-exportArchive")
			.arg("-archivePath")
			.arg(archive)
			.arg("-exportOptionsPlist")
			.arg(options)
			.arg("-exportPath")
			.arg(output)
			.arg("-allowProvisioningUpdates");
		self.authenticate(&mut command);

		let result = command
			.output()
			.context("Cannot run xcodebuild. Install Xcode")?;

		if !result.status.success() {
			let log = format!(
				"{}{}",
				String::from_utf8_lossy(&result.stdout),
				String::from_utf8_lossy(&result.stderr)
			);
			let lines: Vec<&str> = log.lines().filter(|line| line.contains("error")).collect();

			bail!("xcodebuild failed. {}", lines.join("\n"));
		}

		Ok(())
	}
}

/// ビルドで置いたアーカイブを App Store Connect に送る。
pub fn upload(account: &Account, output: &Path) -> Result<()> {
	let work = tempfile::tempdir()?;
	let options = work.path().join("upload.plist");

	fs::write(&options, export_options(&account.team, true))?;
	account
		.export(
			&output.join("Ruvo.xcarchive"),
			&options,
			&work.path().join("upload"),
		)
		.context(
			"Upload failed. The app must first be created in App Store Connect with the same appId",
		)
}
