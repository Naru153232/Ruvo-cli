//! Linux の、その場で結果を返す操作。
//!
//! 主な機能
//! - Wayland と X11 のクリップボード
//! - アプリのデータを置く場所と、利用者の言語
//! - 画像の展開

use ruvo_platform::msg;
use std::path::PathBuf;

use arboard::Clipboard;
use ruvo_desktop::{Os, Picture};
use ruvo_platform::DeviceError;

/// Linux での実装。
#[derive(Default)]
pub struct LinuxOs {
	/// 最初に使うときにつなぐ。コピーした文字は、これを持っている間だけほかのアプリに渡せる。
	pub(super) clipboard: Option<Clipboard>,
	/// ウィンドウと共有する、音声と動画の再生。
	#[cfg(feature = "media")]
	pub players: std::rc::Rc<super::video::Players>,
}

impl LinuxOs {
	/// クリップボードを返す。つながらなければ、次に使うときに試し直す。
	fn clipboard(&mut self) -> Option<&mut Clipboard> {
		if self.clipboard.is_none() {
			match Clipboard::new() {
				Ok(clipboard) => self.clipboard = Some(clipboard),
				Err(error) => eprintln!("[warn] {}", msg!("clipboard.use", error)),
			}
		}

		self.clipboard.as_mut()
	}
}

impl Os for LinuxOs {
	/// `ruvo dev linux` の名前を返す。
	fn name(&self) -> &'static str {
		"linux"
	}

	/// Linux が KiB で公開する物理メモリの総量をバイトに直す。
	fn physical_memory_bytes(&self) -> Option<u64> {
		let info = std::fs::read_to_string("/proc/meminfo").ok()?;
		let total = info
			.lines()
			.find_map(|line| line.strip_prefix("MemTotal:"))?;

		total
			.strip_suffix("kB")?
			.trim()
			.parse::<u64>()
			.ok()?
			.checked_mul(1024)
	}

	/// XDG Base Directory の規則に従う。相対パスの指定は、規則のとおり無視する。
	fn data_directory(&self) -> Option<PathBuf> {
		let directory = |name: &str| {
			std::env::var_os(name)
				.map(PathBuf::from)
				.filter(|path| path.is_absolute())
		};

		directory("XDG_DATA_HOME").or_else(|| Some(directory("HOME")?.join(".local/share")))
	}

	/// GStreamer で再生する。
	#[cfg(feature = "media")]
	fn players(&self) -> Option<&dyn ruvo_desktop::Players> {
		Some(self.players.as_ref())
	}

	/// カーネルが公開するファイルから調べる。
	#[cfg(feature = "native")]
	fn conditions(&self) -> ruvo_desktop::Conditions {
		super::power::conditions()
	}

	/// 環境変数から読む。
	fn language(&self) -> Option<String> {
		language()
	}

	/// `xdg-open` に URL を一つの引数として渡す。シェルは使わない。
	fn open_url(&mut self, url: &str) -> Result<(), DeviceError> {
		let mut child = std::process::Command::new("xdg-open")
			.arg(url)
			.spawn()
			.map_err(|_| DeviceError::Unavailable)?;

		// 終了を待って後片付けをする。UI は止めない。
		std::thread::spawn(move || child.wait());
		Ok(())
	}

	/// 文字以外が入っているときは、何もないとみなす。
	fn read_clipboard(&mut self) -> Option<String> {
		self.clipboard()?.get_text().ok()
	}

	/// 書けなければ、その理由を記録する。文字の中身は記録しない。
	fn write_clipboard(&mut self, text: &str) -> Result<(), DeviceError> {
		let clipboard = self.clipboard().ok_or(DeviceError::Unavailable)?;

		clipboard.set_text(text).map_err(|error| {
			eprintln!("[warn] {}", msg!("clipboard.write", error));
			DeviceError::Denied
		})
	}

	/// 画像を展開する。
	#[cfg(feature = "images")]
	fn decode(&mut self, data: &[u8]) -> Option<Picture> {
		super::picture::decode(data)
	}

	/// 表示中に大きさが変わった画像を、同じ方法で展開し直す。
	#[cfg(feature = "images")]
	fn decoder(&self) -> Option<ruvo_desktop::Decoder> {
		Some(std::rc::Rc::new(|data, max| {
			super::picture::decode_within(data, max).map(Into::into)
		}))
	}

	/// 画像を含まないアプリの配布版には、展開する処理を入れない。
	#[cfg(not(feature = "images"))]
	fn decode(&mut self, _data: &[u8]) -> Option<Picture> {
		None
	}
}

/// 利用者の言語を `ja-JP` の形で返す。`C` や `POSIX` なら `None`。
pub fn language() -> Option<String> {
	// 空の値は、指定がないものとして次を見る。
	let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
		.into_iter()
		.filter_map(|name| std::env::var(name).ok())
		.find(|value| !value.is_empty())?;
	let name = locale.split(['.', '@']).next()?;

	(!matches!(name, "" | "C" | "POSIX")).then(|| name.replace('_', "-"))
}
