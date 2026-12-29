//! Linux の端末の状態。カーネルのファイルと、ディストリビューションにある道具を使う。
//!
//! 道具がない環境では unavailable にする。引数はシェルを通さずに渡す。

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use ruvo_platform::DeviceError;
use serde_json::{Value, json};

/// 道具がすぐに失敗したかを見るまでの時間。
const STARTUP: Duration = Duration::from_millis(300);
/// 画面の明るさを公開している場所。
const BACKLIGHT: &str = "/sys/class/backlight";

/// 一行のファイルを読む。なければ空。
fn read(path: &str) -> String {
	fs::read_to_string(path)
		.unwrap_or_default()
		.trim()
		.to_owned()
}

/// `ja_JP.UTF-8` の文字コードと追加の指定を除く。
fn without_encoding(locale: &str) -> &str {
	locale.split(['.', '@']).next().unwrap_or_default()
}

/// 機種、OS の版、言語、時間帯。
pub(super) fn device() -> Value {
	let release = read("/etc/os-release");
	let field = |key: &str| {
		release
			.lines()
			.find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
			.map(|value| value.trim_matches('"').to_owned())
	};
	let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
		.iter()
		.find_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
		.map(|value| without_encoding(&value).to_owned())
		.unwrap_or_default();
	let preferred = env::var("LANGUAGE").unwrap_or_default();
	let mut languages: Vec<String> = preferred
		.split(':')
		.filter(|name| !name.is_empty())
		.map(|name| without_encoding(name).replace('_', "-"))
		.collect();

	if languages.is_empty() && !locale.is_empty() {
		languages.push(locale.replace('_', "-"));
	}

	// /etc/localtime は zoneinfo の中の時間帯を指す。
	let zone = env::var("TZ")
		.ok()
		.filter(|value| !value.is_empty())
		.or_else(|| {
			let target = fs::read_link("/etc/localtime").ok()?;
			let target = target.to_str()?;

			Some(target.split_once("zoneinfo/")?.1.to_owned())
		})
		.unwrap_or_default();

	json!({
		"model": read("/sys/class/dmi/id/product_name"),
		"modelIdentifier": read("/sys/class/dmi/id/product_version"),
		"systemName": field("NAME").unwrap_or_else(|| "Linux".to_owned()),
		"systemVersion": field("VERSION_ID").unwrap_or_else(|| read("/proc/sys/kernel/osrelease")),
		"idiom": "unknown",
		"locale": locale,
		"languages": languages,
		"timeZone": zone,
		"isSimulator": false,
	})
}

/// 最初に見つかる画面の明るさの場所と、その最大値。
fn backlight() -> Option<(PathBuf, f64)> {
	let path = fs::read_dir(BACKLIGHT).ok()?.flatten().next()?.path();
	let maximum: f64 = read(path.join("max_brightness").to_str()?).parse().ok()?;

	(maximum > 0.0).then_some((path, maximum))
}

/// 0 から 1 の明るさ。内蔵の画面がなければ None。
pub(super) fn brightness() -> Option<f64> {
	let (path, maximum) = backlight()?;
	let value: f64 = read(path.join("brightness").to_str()?).parse().ok()?;

	Some((value / maximum).clamp(0.0, 1.0))
}

/// ファイルには root の権限がいるので、logind に頼む。
pub(super) fn set_brightness(value: f64) -> Result<(), DeviceError> {
	let (path, maximum) = backlight().ok_or(DeviceError::Unavailable)?;
	let name = path.file_name().ok_or(DeviceError::Unavailable)?;
	let level = ((value * maximum).round() as u64).to_string();
	let status = Command::new("busctl")
		.args([
			"call",
			"org.freedesktop.login1",
			"/org/freedesktop/login1/session/auto",
			"org.freedesktop.login1.Session",
			"SetBrightness",
			"ssu",
			"backlight",
		])
		.arg(name)
		.arg(level)
		.stdin(Stdio::null())
		.status()
		.map_err(|_| DeviceError::Unavailable)?;

	if status.success() {
		Ok(())
	} else {
		Err(DeviceError::Unavailable)
	}
}

/// 始めたプログラムの終わりを別のスレッドで待つ。
fn launch(program: &str, args: &[&str]) -> Result<(), DeviceError> {
	let mut child = Command::new(program)
		.args(args)
		.stdin(Stdio::null())
		.spawn()
		.map_err(|_| DeviceError::Unavailable)?;

	thread::spawn(move || child.wait());
	Ok(())
}

/// GNOME か KDE の設定を開く。共通の「このアプリの設定」はない。
pub(super) fn open_settings() -> Result<(), DeviceError> {
	launch("gnome-control-center", &["applications"])
		.or_else(|_| launch("systemsettings", &[]))
		.or_else(|_| launch("systemsettings5", &[]))
}

/// 既定のアプリで開く。
pub(super) fn open_url(url: &str) -> Result<(), DeviceError> {
	launch("xdg-open", &[url])
}

/// 自動で画面を消さないようにしている間のプログラム。
///
/// `cat` は標準入力が閉じるまで動くので、アプリが終了すれば一緒に終わる。
#[derive(Default)]
pub(super) struct Awake(Option<Child>);

impl Awake {
	/// 指定を始めるか、やめる。
	pub(super) fn set(&mut self, disabled: bool) -> Result<(), DeviceError> {
		if !disabled {
			if let Some(mut child) = self.0.take() {
				drop(child.stdin.take());
				thread::spawn(move || child.wait());
			}

			return Ok(());
		}

		if self.0.is_some() {
			return Ok(());
		}

		let gnome = [
			"--inhibit",
			"idle",
			"--reason",
			"Ruvo setIdleTimerDisabled",
			"cat",
		];
		let logind = [
			"--what=idle",
			"--who=Ruvo",
			"--why=setIdleTimerDisabled",
			"cat",
		];

		self.0 = hold("gnome-session-inhibit", &gnome).or_else(|| hold("systemd-inhibit", &logind));

		if self.0.is_some() {
			Ok(())
		} else {
			Err(DeviceError::Unavailable)
		}
	}
}

/// 止める指定を持つプログラムを始める。すぐに終わった場合は None。
fn hold(program: &str, args: &[&str]) -> Option<Child> {
	let mut child = Command::new(program)
		.args(args)
		.stdin(Stdio::piped())
		.stdout(Stdio::null())
		.spawn()
		.ok()?;

	thread::sleep(STARTUP);
	matches!(child.try_wait(), Ok(None)).then_some(child)
}
