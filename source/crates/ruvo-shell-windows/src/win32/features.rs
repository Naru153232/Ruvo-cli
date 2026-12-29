//! TS の `ruvo/windows` から呼ばれる機能。
//!
//! 主な機能
//! - アクセントカラー、タイトルバーの背景、タスクバーの進み具合
//! - ファイルの関連付けと、起動時の引数
//!
//! Engine の処理中には実行せず、自分に送ったメッセージで順に実行して結果を返す。

use std::ffi::c_void;
use std::io::Read;

use ruvo_platform::{DeviceError, NativeCall, ServiceReply};
use serde_json::{Value, json};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{
	DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
	DWMWA_SYSTEMBACKDROP_TYPE, DwmSetWindowAttribute,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::{
	HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW,
	RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{
	ITaskbarList3, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, TBPF_ERROR,
	TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{HSTRING, PCWSTR, w};

use super::jumplist;
use super::window::Window;

/// たまった呼び出しを実行するよう、自分に知らせるメッセージ。
pub const WM_NATIVE: u32 = WM_APP + 3;

/// 起動時のファイルを読む上限。JSON にしても応答の上限に収まる大きさにする。
const FILE_LIMIT: u64 = 512 * 1024;

/// 進み具合を整数で渡すときの全体の値。
const PROGRESS: u64 = 10_000;

/// 関連付けると、開いただけでコードが動きうる拡張子。
const REFUSED: [&str; 20] = [
	"bat", "cmd", "com", "cpl", "dll", "exe", "hta", "jar", "js", "lnk", "msc", "msi", "pif",
	"ps1", "reg", "scr", "url", "vbe", "vbs", "wsf",
];

/// 文字列の項目を読む。空か `limit` バイトを超える値と、制御文字は拒否する。
pub fn text<'a>(args: &'a Value, name: &str, limit: usize) -> Result<&'a str, DeviceError> {
	let value = args
		.get(name)
		.and_then(Value::as_str)
		.ok_or(DeviceError::Invalid)?;

	if value.is_empty() || value.len() > limit || value.chars().any(char::is_control) {
		return Err(DeviceError::Invalid);
	}

	Ok(value)
}

/// 利用者のアクセントカラーを `#rrggbb` で返す。
fn accent_color() -> Result<String, DeviceError> {
	let mut value = 0u32;
	let mut size = size_of::<u32>() as u32;

	// SAFETY: 文字列は静的で、書き込み先は size バイトの領域である。種類も32ビットの数に限る。
	let result = unsafe {
		RegGetValueW(
			HKEY_CURRENT_USER,
			w!("Software\\Microsoft\\Windows\\DWM"),
			w!("AccentColor"),
			RRF_RT_REG_DWORD,
			None,
			Some((&raw mut value).cast::<c_void>()),
			Some(&mut size),
		)
	};

	if result.is_err() {
		return Err(DeviceError::Unavailable);
	}

	// 保存される順は、下位から赤、緑、青、不透明度。
	let [red, green, blue, _] = value.to_le_bytes();

	Ok(format!("#{red:02x}{green:02x}{blue:02x}"))
}

/// `.` のない小文字の拡張子を確かめる。
fn extension(args: &Value) -> Result<String, DeviceError> {
	let value = text(args, "extension", 17)?;
	let value = value
		.strip_prefix('.')
		.unwrap_or(value)
		.to_ascii_lowercase();
	let is_plain = !value.is_empty()
		&& value.len() <= 16
		&& value.bytes().all(|byte| byte.is_ascii_alphanumeric());

	if !is_plain || REFUSED.contains(&value.as_str()) {
		return Err(DeviceError::Invalid);
	}

	Ok(value)
}

/// このアプリと拡張子に固有の、ファイルの種類の名前を返す。
fn program_id(extension: &str) -> Result<String, DeviceError> {
	let path = std::env::current_exe().map_err(|_| DeviceError::Unavailable)?;
	let stem: String = path
		.file_stem()
		.and_then(|name| name.to_str())
		.ok_or(DeviceError::Unavailable)?
		.chars()
		.filter(char::is_ascii_alphanumeric)
		.collect();

	Ok(format!("Ruvo.{stem}.{extension}"))
}

/// 利用者ごとの設定に文字列を書く。`name` が `None` ならキーの既定の値にする。
fn set_registry(key: &str, name: Option<&str>, value: &str) -> Result<(), DeviceError> {
	let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
	let name = name.map(HSTRING::from);
	let name = name
		.as_ref()
		.map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));

	// SAFETY: 文字列は呼び出しの間有効で、data の大きさはバイト数で正しく伝える。
	let result = unsafe {
		RegSetKeyValueW(
			HKEY_CURRENT_USER,
			&HSTRING::from(key),
			name,
			REG_SZ.0,
			Some(data.as_ptr().cast::<c_void>()),
			(data.len() * 2) as u32,
		)
	};

	result.ok().map_err(|_| DeviceError::Io)
}

/// 関連付けの変更を、エクスプローラーに知らせる。
fn refresh_associations() {
	// SAFETY: この通知は、追加の値を受け取らない。
	unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// 「プログラムから開く」の候補に加える。利用者が選んだ既定のアプリは変えない。
fn associate(args: &Value) -> Result<(), DeviceError> {
	let extension = extension(args)?;
	let description = text(args, "description", 128)?;
	let id = program_id(&extension)?;
	let path = std::env::current_exe().map_err(|_| DeviceError::Unavailable)?;
	let command = format!("\"{}\" \"%1\"", path.display());
	let class = format!("Software\\Classes\\{id}");

	set_registry(&class, None, description)?;
	set_registry(&format!("{class}\\shell\\open\\command"), None, &command)?;
	set_registry(
		&format!("Software\\Classes\\.{extension}\\OpenWithProgids"),
		Some(&id),
		"",
	)?;
	refresh_associations();
	Ok(())
}

/// [`associate`] で加えたものだけを消す。
fn dissociate(args: &Value) -> Result<(), DeviceError> {
	let extension = extension(args)?;
	let id = program_id(&extension)?;
	let list = format!("Software\\Classes\\.{extension}\\OpenWithProgids");

	// SAFETY: 文字列は呼び出しの間有効である。このアプリが作ったキーと値だけを指す。
	// ないときは失敗するだけなので、結果は使わない。
	unsafe {
		let _ = RegDeleteTreeW(
			HKEY_CURRENT_USER,
			&HSTRING::from(format!("Software\\Classes\\{id}")),
		);
		let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(list), &HSTRING::from(id));
	}

	refresh_associations();
	Ok(())
}

/// 起動時の引数を返す。
fn launch_arguments() -> Vec<String> {
	std::env::args_os()
		.skip(1)
		.filter_map(|value| value.into_string().ok())
		.collect()
}

/// 起動時に渡された最初のファイルを読む。利用者が開いたファイル以外は読まない。
fn read_launch_file() -> Result<Value, DeviceError> {
	let Some(path) = std::env::args_os()
		.skip(1)
		.map(std::path::PathBuf::from)
		.find(|path| path.is_file())
	else {
		return Ok(Value::Null);
	};
	let file = std::fs::File::open(&path).map_err(|_| DeviceError::Io)?;
	let mut bytes = Vec::new();

	file.take(FILE_LIMIT + 1)
		.read_to_end(&mut bytes)
		.map_err(|_| DeviceError::Io)?;

	if bytes.len() as u64 > FILE_LIMIT {
		return Err(DeviceError::TooLarge);
	}

	let text = String::from_utf8(bytes).map_err(|_| DeviceError::Corrupt)?;
	let name = path.file_name().map(|name| name.to_string_lossy());

	Ok(json!({ "name": name, "text": text }))
}

impl Window {
	/// 呼び出しをためて、後で実行するよう自分に知らせる。
	pub fn queue_native(&self, calls: Vec<(u64, NativeCall)>) {
		if calls.is_empty() {
			return;
		}

		self.native.borrow_mut().extend(calls);

		// SAFETY: 自分のウィンドウに番号だけを送る。
		let _ = unsafe { PostMessageW(Some(self.handle.get()), WM_NATIVE, WPARAM(0), LPARAM(0)) };
	}

	/// たまった呼び出しを順に実行し、結果を Engine に返す。
	pub fn perform_native(&self) {
		// C++ のコードとバックグラウンド処理から届いたものは、Host が処理のたびに受け取る。
		#[cfg(feature = "native")]
		self.drive(|_| ());

		let calls = self.native.take();

		for (token, call) in calls {
			let result = self
				.native_call(&call)
				.map(|value| ServiceReply::Json(value.to_string()));

			self.drive(|host| host.engine.complete_service(token, result));
		}
	}

	/// 手続きを1つ実行する。
	fn native_call(&self, call: &NativeCall) -> Result<Value, DeviceError> {
		let args: Value = serde_json::from_str(&call.args).map_err(|_| DeviceError::Invalid)?;
		let done = match call.method.as_str() {
			"accentColor" => return accent_color().map(Value::String),
			"launchArguments" => return Ok(json!(launch_arguments())),
			"readLaunchFile" => return read_launch_file(),
			"setBackdrop" => self.set_backdrop(&args),
			"setProgress" => self.set_progress(&args),
			"setJumpList" => jumplist::set(&args),
			"setTray" => self.set_tray(&args),
			"removeTray" => {
				self.remove_tray();
				// 戻す手段のないまま隠れ続けないようにする。
				if self.is_hidden() {
					self.show_window();
				}

				Ok(())
			}
			"setKeepRunning" => self.set_keep_running(&args),
			"showWindow" => {
				self.show_window();
				Ok(())
			}
			"quit" => {
				self.quit();
				Ok(())
			}
			"showNotification" => self.show_notification(&args),
			"associateFile" => associate(&args),
			"removeFileAssociation" => dissociate(&args),
			_ => Err(DeviceError::Unavailable),
		};

		done.map(|()| Value::Null)
	}

	/// タイトルバーの背景の素材を変える。
	fn set_backdrop(&self, args: &Value) -> Result<(), DeviceError> {
		let kind = match text(args, "backdrop", 16)? {
			"none" => DWMSBT_NONE,
			"mica" => DWMSBT_MAINWINDOW,
			"micaAlt" => DWMSBT_TABBEDWINDOW,
			"acrylic" => DWMSBT_TRANSIENTWINDOW,
			_ => return Err(DeviceError::Invalid),
		};

		// SAFETY: 値は呼び出しの間有効な、この項目の型の値である。
		unsafe {
			DwmSetWindowAttribute(
				self.handle.get(),
				DWMWA_SYSTEMBACKDROP_TYPE,
				(&raw const kind).cast::<c_void>(),
				size_of_val(&kind) as u32,
			)
		}
		.map_err(|_| DeviceError::Unavailable)
	}

	/// タスクバーのボタンに進み具合を表示する。
	fn set_progress(&self, args: &Value) -> Result<(), DeviceError> {
		let state = match text(args, "state", 16)? {
			"normal" => TBPF_NORMAL,
			"paused" => TBPF_PAUSED,
			"error" => TBPF_ERROR,
			_ => return Err(DeviceError::Invalid),
		};
		let (state, amount) = match args.get("value") {
			Some(Value::Null) => (TBPF_NOPROGRESS, None),
			Some(Value::String(value)) if value == "indeterminate" => (TBPF_INDETERMINATE, None),
			Some(value) => {
				let value = value.as_f64().ok_or(DeviceError::Invalid)?;

				if !(0.0..=1.0).contains(&value) {
					return Err(DeviceError::Invalid);
				}

				(state, Some((value * PROGRESS as f64).round() as u64))
			}
			None => return Err(DeviceError::Invalid),
		};

		// SAFETY: COM はメインスレッドで初期化済みで、作った部品はこの中だけで使う。
		unsafe {
			let taskbar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
				.map_err(|_| DeviceError::Unavailable)?;

			taskbar.HrInit().map_err(|_| DeviceError::Unavailable)?;

			if let Some(amount) = amount {
				taskbar
					.SetProgressValue(self.handle.get(), amount, PROGRESS)
					.map_err(|_| DeviceError::Io)?;
			}

			taskbar
				.SetProgressState(self.handle.get(), state)
				.map_err(|_| DeviceError::Io)
		}
	}

	/// 閉じるボタンを押しても、通知領域に残って動き続けるかを決める。
	///
	/// 隠れたウィンドウを戻す場所が必要なので、アイコンがなければ拒否する。
	fn set_keep_running(&self, args: &Value) -> Result<(), DeviceError> {
		let enabled = args
			.get("enabled")
			.and_then(Value::as_bool)
			.ok_or(DeviceError::Invalid)?;

		if enabled && !self.tray.borrow().added {
			return Err(DeviceError::Denied);
		}

		self.keep_running.set(enabled);
		Ok(())
	}

	/// アクセントカラーの変更をアプリに知らせる。
	pub fn accent_changed(&self) {
		if let Ok(color) = accent_color() {
			self.emit_native("accentColor", &Value::String(color));
		}
	}

	/// 続けて届く値をアプリに渡す。
	pub fn emit_native(&self, name: &str, data: &Value) {
		let data = data.to_string();

		self.drive(|host| host.engine.native_event("windows", name, &data));
	}
}
