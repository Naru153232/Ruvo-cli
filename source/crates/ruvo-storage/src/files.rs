//! アプリ専用の小さなファイル。設定辞書と別の場所に一件ずつ格納する。

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use base64::{Engine, prelude::BASE64_STANDARD};

use super::private::{check, directory, exists, io_error, read, replace};
use ruvo_platform::{
	FILE_BYTES, FILE_COUNT, FILE_NAME_BYTES, FILE_TEXT_BYTES, FileOp, StorageError as Error,
	StorageResult,
};

/// 表示名を UTF-8 の十六進表記に変換し、OS ごとの大文字小文字や正規化の差をなくす。
fn encode(name: &str) -> String {
	let mut output = String::with_capacity(name.len() * 2 + 4);

	for byte in name.bytes() {
		write!(output, "{byte:02x}").expect("文字列への書き込み");
	}

	output.push_str(".txt");
	output
}

/// アプリが作成できる形式だけを一覧に載せる。一時ファイルや他の名前は除く。
fn decode(file: &str) -> Option<String> {
	let hex = file.strip_suffix(".txt")?;

	if hex.len() > FILE_NAME_BYTES * 2 || !hex.len().is_multiple_of(2) || !hex.is_ascii() {
		return None;
	}

	let bytes = (0..hex.len())
		.step_by(2)
		.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
		.collect::<Option<Vec<_>>>()?;
	let name = String::from_utf8(bytes).ok()?;

	FileOp::validate_text(&name, "").ok()?;
	(encode(&name) == file).then_some(name)
}

/// 呼び出し元の JS と同じ UTF-16 の順序で返す。ファイル本体を開かずに列挙する。
fn list(folder: &Path) -> Result<Vec<String>, Error> {
	let mut names = Vec::new();

	for item in fs::read_dir(folder).map_err(io_error)? {
		let item = item.map_err(io_error)?;

		if let Some(name) = item.file_name().to_str().and_then(decode)
			&& exists(&item.path())?
		{
			if names.len() == FILE_COUNT {
				return Err(Error::TooLarge);
			}

			names.push(name);
		}
	}

	names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
	Ok(names)
}

/// 上書きの許可と件数の上限を確かめてから、一度に差し替える。
fn write(
	folder: &Path,
	name: &str,
	data: &[u8],
	overwrite: bool,
	cancelled: &AtomicBool,
) -> StorageResult {
	let path = folder.join(encode(name));

	if exists(&path)? {
		if !overwrite {
			return Err(Error::Exists);
		}
	} else if list(folder)?.len() >= FILE_COUNT {
		return Err(Error::TooLarge);
	}

	check(cancelled)?;
	replace(&path, data, cancelled)?;
	Ok(None)
}

/// 条件付き保存でもテキスト読み込みと同じ長さ・文字コードの制限を適用する。
fn read_text(folder: &Path, name: &str) -> StorageResult {
	read(&folder.join(encode(name)), FILE_TEXT_BYTES)?
		.map(|bytes| String::from_utf8(bytes).map_err(|_| Error::Corrupt))
		.transpose()
}

/// 領域のロックを取得した状態で存在確認と変更を続けて行う。
pub(super) fn execute(scope: &Path, op: FileOp, cancelled: &AtomicBool) -> StorageResult {
	let folder = directory(scope, "files-v1")?;

	match op {
		FileOp::Read(name) => read_text(&folder, &name),
		FileOp::ReadBytes(name) => Ok(read(&folder.join(encode(&name)), FILE_BYTES)?
			.map(|bytes| BASE64_STANDARD.encode(bytes))),
		FileOp::List => serde_json::to_string(&list(&folder)?)
			.map(Some)
			.map_err(|_| Error::Io),
		FileOp::Write {
			name,
			text,
			overwrite,
		} => write(&folder, &name, text.as_bytes(), overwrite, cancelled),
		FileOp::CompareAndSwap {
			name,
			expected,
			text,
		} => {
			if read_text(&folder, &name)? != expected {
				return Ok(None);
			}

			write(&folder, &name, text.as_bytes(), true, cancelled)?;
			Ok(Some("1".into()))
		}
		FileOp::WriteBytes {
			name,
			data,
			overwrite,
		} => write(&folder, &name, &data, overwrite, cancelled),
		FileOp::Remove(name) => {
			let path = folder.join(encode(&name));

			if exists(&path)? {
				check(cancelled)?;
				fs::remove_file(path).map_err(io_error)?;
			}

			Ok(None)
		}
	}
}
