//! アプリ専用のファイル。アプリは保存先のパスを指定しない。

use crate::DeviceError;

pub const FILE_NAME_BYTES: usize = 96;
pub const FILE_TEXT_BYTES: usize = 256 * 1024;
pub const FILE_COUNT: usize = 128;
/// 画像などのバイト列の上限。
pub const FILE_BYTES: usize = 4 * 1024 * 1024;

/// ファイル名や内容をログに出さないため Debug を提供しない。
pub enum FileOp {
	Read(String),
	Write {
		name: String,
		text: String,
		overwrite: bool,
	},
	/// 同じ領域のロック中に読み比べ、一致したときだけ差し替える。
	/// 未作成は None。結果は成功時に "1"、競合時に None。
	CompareAndSwap {
		name: String,
		expected: Option<String>,
		text: String,
	},
	/// 結果は Base64 の文字列。
	ReadBytes(String),
	WriteBytes {
		name: String,
		data: Vec<u8>,
		overwrite: bool,
	},
	Remove(String),
	List,
}

impl FileOp {
	/// ホストを直接呼び出すテストや独自の実装でも同じ制限を使う。
	pub fn validate(&self) -> Result<(), DeviceError> {
		match self {
			Self::List => Ok(()),
			Self::Read(name) | Self::ReadBytes(name) | Self::Remove(name) => {
				Self::validate_text(name, "")
			}
			Self::WriteBytes { name, data, .. } => {
				Self::validate_text(name, "")?;

				if data.len() > FILE_BYTES {
					return Err(DeviceError::TooLarge);
				}

				Ok(())
			}
			Self::Write { name, text, .. } => Self::validate_text(name, text),
			Self::CompareAndSwap {
				name,
				expected,
				text,
			} => {
				Self::validate_text(name, text)?;
				Self::validate_text(name, expected.as_deref().unwrap_or_default())
			}
		}
	}

	/// 単一の表示名だけを受け付ける。サイズは名前、本文ともに UTF-8 のバイト数。
	pub fn validate_text(name: &str, text: &str) -> Result<(), DeviceError> {
		if name.is_empty()
			|| name.starts_with('.')
			|| name.contains(['/', '\\', ':'])
			|| name.chars().any(char::is_control)
			|| name.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') != name
		{
			return Err(DeviceError::Invalid);
		}

		if name.len() > FILE_NAME_BYTES || text.len() > FILE_TEXT_BYTES {
			return Err(DeviceError::TooLarge);
		}

		Ok(())
	}
}
