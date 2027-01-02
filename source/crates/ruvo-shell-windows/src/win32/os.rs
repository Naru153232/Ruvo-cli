//! 共有の処理から呼ばれる、Windows の操作をまとめる。

use std::ffi::c_void;
use std::path::PathBuf;

use ruvo_desktop::{Os, Picture};
use ruvo_platform::{ControlSupport, DeviceError, DialogSupport};
use windows::Win32::Foundation::HWND;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use super::{clipboard, picture};

/// 言語の名前の、終わりの印を含む最大の長さ（LOCALE_NAME_MAX_LENGTH）。
const LOCALE_LENGTH: usize = 85;

/// Windows の操作。クリップボードの持ち主になるウィンドウを覚える。
pub struct Windows {
	pub window: HWND,
	/// ウィンドウと共有する、音声と動画の再生。
	#[cfg(feature = "media")]
	pub players: std::rc::Rc<super::video::Players>,
}

impl Os for Windows {
	/// `ruvo dev windows` の名前を返す。
	fn name(&self) -> &'static str {
		"windows"
	}

	/// Windows が使用できる物理メモリの総量をバイトで返す。
	fn physical_memory_bytes(&self) -> Option<u64> {
		let mut status = MEMORYSTATUSEX {
			dwLength: size_of::<MEMORYSTATUSEX>() as u32,
			..Default::default()
		};

		// SAFETY: OS の照会に必要な書き込み先を呼び出し元が所有し、構造体の実寸を渡す。
		// どのスレッドからも同期的に呼び出せ、関数から戻った後はポインターを使わない。
		unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
		Some(status.ullTotalPhys)
	}

	/// Windows だけの機能を使えることを知らせる。
	fn native_modules(&self) -> &'static [&'static str] {
		&["windows"]
	}

	/// コモン コントロールで表示できる種類を返す。
	fn controls(&self) -> Vec<ControlSupport> {
		super::control::supported(self.window)
	}

	/// 警告、一覧、メニュー、日付と時刻の選択を返す。
	fn dialog_support(&self) -> DialogSupport {
		super::dialog::support()
	}

	/// Media Foundation で再生する。
	#[cfg(feature = "media")]
	fn players(&self) -> Option<&dyn ruvo_desktop::Players> {
		Some(self.players.as_ref())
	}

	/// OS の通信と電源の状態から調べる。
	#[cfg(feature = "native")]
	fn conditions(&self) -> ruvo_desktop::Conditions {
		super::power::conditions()
	}

	/// 関連付けられたアプリで開く。シェルの解釈を通さない。
	fn open_url(&mut self, url: &str) -> Result<(), DeviceError> {
		// 名前だけで起動すると、アプリと同じフォルダーに置かれた偽物が先に選ばれる。
		let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
		let program = PathBuf::from(windows).join("System32\\rundll32.exe");
		let mut child = std::process::Command::new(program)
			.args(["url.dll,FileProtocolHandler", url])
			.spawn()
			.map_err(|_| DeviceError::Unavailable)?;

		// 終了を待って後片付けをする。UI は止めない。
		std::thread::spawn(move || child.wait());
		Ok(())
	}

	/// 利用者の言語と地域を返す。
	fn language(&self) -> Option<String> {
		let mut buffer = [0u16; LOCALE_LENGTH];

		// SAFETY: 書き込み先の長さは、スライスが伝える。
		let count = unsafe { GetUserDefaultLocaleName(&mut buffer) };
		// 返される長さは、終わりの印を含む。失敗すると0になる。
		let length = usize::try_from(count).ok()?.checked_sub(1)?;

		String::from_utf16(&buffer[..length]).ok()
	}

	/// 利用者ごとの、ほかの PC と同期しない保存先を返す。
	fn data_directory(&self) -> Option<PathBuf> {
		// SAFETY: 受け取った文字列は読み終えた後に一度だけ解放し、その後は使わない。
		unsafe {
			let path = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
			let text = path.to_string();

			CoTaskMemFree(Some(path.0.cast_const().cast::<c_void>()));
			text.ok().map(PathBuf::from)
		}
	}

	/// クリップボードの文字を読む。
	fn read_clipboard(&mut self) -> Option<String> {
		clipboard::read(self.window)
	}

	/// クリップボードに文字を書く。
	fn write_clipboard(&mut self, text: &str) -> Result<(), DeviceError> {
		clipboard::write(self.window, text)
	}

	/// 画像を展開する。
	fn decode(&mut self, data: &[u8]) -> Option<Picture> {
		picture::decode(data)
	}

	/// 描画もウィンドウのスレッドで行うので、COM を初期化し直さずに同じ方法で展開できる。
	fn decoder(&self) -> Option<ruvo_desktop::Decoder> {
		Some(std::rc::Rc::new(|data, max| {
			picture::decode_within(data, max).map(Into::into)
		}))
	}
}
