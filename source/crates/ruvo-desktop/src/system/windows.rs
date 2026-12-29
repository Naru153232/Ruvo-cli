//! Windows の端末の状態。Win32 の関数と、OS に付属する PowerShell を使う。
//!
//! windows クレートの機能を増やさず、使う関数だけを宣言する。

use std::env;
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr;

use ruvo_platform::DeviceError;
use serde_json::{Value, json};

/// コンソールの窓を出さない。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// HKEY_LOCAL_MACHINE。
const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
/// 文字列の値だけを読む指定 (RRF_RT_REG_SZ)。
const STRING_VALUE: u32 = 2;
/// 指定を次に変えるまで保ち、画面と本体を止めない。
const CONTINUOUS: u32 = 0x8000_0000;
const DISPLAY_REQUIRED: u32 = 2;
const SYSTEM_REQUIRED: u32 = 1;

// SAFETY: 各 Windows の公式の宣言と同じ形。
#[link(name = "advapi32")]
unsafe extern "system" {
	fn RegGetValueW(
		key: isize,
		path: *const u16,
		name: *const u16,
		flags: u32,
		kind: *mut u32,
		data: *mut c_void,
		size: *mut u32,
	) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
	fn GetUserDefaultLocaleName(name: *mut u16, length: i32) -> i32;
	fn SetThreadExecutionState(flags: u32) -> u32;
}

/// NUL で終わる UTF-16 にする。
fn wide(text: &str) -> Vec<u16> {
	OsStr::new(text).encode_wide().chain([0]).collect()
}

/// レジストリの文字列を読む。なければ空。
fn registry(path: &str, name: &str) -> String {
	let mut buffer = [0_u16; 256];
	let mut size = size_of_val(&buffer) as u32;
	// SAFETY: 文字列は NUL で終わり、書き込み先の大きさをバイトで伝える。
	let result = unsafe {
		RegGetValueW(
			LOCAL_MACHINE,
			wide(path).as_ptr(),
			wide(name).as_ptr(),
			STRING_VALUE,
			ptr::null_mut(),
			buffer.as_mut_ptr().cast(),
			&mut size,
		)
	};

	if result != 0 {
		return String::new();
	}

	// 大きさは終わりの NUL を含むバイト数。
	let length = (size as usize / 2).saturating_sub(1).min(buffer.len());

	String::from_utf16_lossy(&buffer[..length])
}

/// 利用者の言語と地域を `ja-JP` の形で返す。
fn locale() -> String {
	let mut buffer = [0_u16; 85];
	// SAFETY: 書き込み先の長さを伝える。
	let count = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
	let length = usize::try_from(count).unwrap_or(0).saturating_sub(1);

	String::from_utf16_lossy(&buffer[..length])
}

/// ICU で IANA の時間帯の名前を調べる。古い Windows では空。
fn time_zone() -> String {
	type DefaultZone = unsafe extern "C" fn(*mut u16, i32, *mut i32) -> i32;

	// 同じ名前の偽物を読まないよう、System32 の場所を指定する。
	let path = system_root().join("System32\\icu.dll");
	let mut buffer = [0_u16; 128];
	let mut status = 0;
	// SAFETY: OS の ICU で、初期化の処理に前提はない。
	let Ok(library) = (unsafe { libloading::Library::new(path) }) else {
		return String::new();
	};
	// SAFETY: ucal_getDefaultTimeZone の C の宣言と同じ形。
	let Ok(find) = (unsafe { library.get::<DefaultZone>(b"ucal_getDefaultTimeZone\0") }) else {
		return String::new();
	};
	// SAFETY: 書き込み先の長さと、0 にした状態を渡す。
	let length = unsafe { find(buffer.as_mut_ptr(), buffer.len() as i32, &mut status) };

	// 正の状態は失敗。
	if status > 0 {
		return String::new();
	}

	String::from_utf16_lossy(&buffer[..(length.max(0) as usize).min(buffer.len())])
}

/// Windows の場所。
fn system_root() -> PathBuf {
	env::var_os("SystemRoot")
		.unwrap_or_else(|| "C:\\Windows".into())
		.into()
}

/// 機種、OS の版、言語、時間帯。
pub(super) fn device() -> Value {
	const BIOS: &str = "HARDWARE\\DESCRIPTION\\System\\BIOS";
	const VERSION: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";

	let build = registry(VERSION, "CurrentBuildNumber");
	// Windows 11 も内部の版は 10.0 で、ビルド番号で区別する。
	let release = if build.parse::<u32>().is_ok_and(|number| number >= 22000) {
		"11"
	} else {
		"10"
	};
	let locale = locale();

	json!({
		"model": registry(BIOS, "SystemProductName"),
		"modelIdentifier": registry(BIOS, "SystemSKU"),
		"systemName": "Windows",
		"systemVersion": format!("{release} ({build})"),
		"idiom": "unknown",
		"locale": locale,
		"languages": [locale],
		"timeZone": time_zone(),
		"isSimulator": false,
	})
}

/// PowerShell で一行を実行し、標準出力を返す。失敗は None。
fn powershell(script: &str) -> Option<String> {
	let program = system_root().join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
	let output = Command::new(program)
		.args(["-NoProfile", "-NonInteractive", "-Command", script])
		.creation_flags(CREATE_NO_WINDOW)
		.stdin(Stdio::null())
		.output()
		.ok()?;

	output
		.status
		.success()
		.then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// 内蔵の画面の明るさ。外付けの画面だけの PC では None。
pub(super) fn brightness() -> Option<f64> {
	let text = powershell(
		"$ErrorActionPreference='Stop'; (Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness)[0].CurrentBrightness",
	)?;

	Some((text.parse::<f64>().ok()? / 100.0).clamp(0.0, 1.0))
}

/// 内蔵の画面の明るさを変える。値は数字だけを文に入れる。
pub(super) fn set_brightness(value: f64) -> Result<(), DeviceError> {
	let percent = (value * 100.0).round() as u8;
	let script = format!(
		"$ErrorActionPreference='Stop'; Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=1;Brightness={percent}}} | Out-Null"
	);

	powershell(&script)
		.map(|_| ())
		.ok_or(DeviceError::Unavailable)
}

/// 既定のアプリで開く。ホストの openLink と同じ方法で、シェルを通さない。
pub(super) fn open_url(url: &str) -> Result<(), DeviceError> {
	let mut child = Command::new(system_root().join("System32\\rundll32.exe"))
		.args(["url.dll,FileProtocolHandler", url])
		.spawn()
		.map_err(|_| DeviceError::Unavailable)?;

	std::thread::spawn(move || child.wait());
	Ok(())
}

/// アプリごとの画面はないので、インストール済みのアプリの一覧を開く。
pub(super) fn open_settings() -> Result<(), DeviceError> {
	open_url("ms-settings:appsfeatures")
}

/// 画面を消さない指定。呼んだスレッドが終わると OS が外すので、読み取りのスレッドで呼ぶ。
#[derive(Default)]
pub(super) struct Awake(());

impl Awake {
	/// 指定を始めるか、やめる。
	pub(super) fn set(&mut self, disabled: bool) -> Result<(), DeviceError> {
		let flags = if disabled {
			CONTINUOUS | DISPLAY_REQUIRED | SYSTEM_REQUIRED
		} else {
			CONTINUOUS
		};

		// SAFETY: 指定の値だけを渡す。
		if unsafe { SetThreadExecutionState(flags) } == 0 {
			Err(DeviceError::Unavailable)
		} else {
			Ok(())
		}
	}
}
