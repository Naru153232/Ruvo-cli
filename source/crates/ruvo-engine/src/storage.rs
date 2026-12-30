//! SDK の設定とファイル操作をホストに渡す。値を画面の更新、開発サーバーやデバッグログには流さない。

use base64::{Engine, prelude::BASE64_STANDARD};
use ruvo_platform::{
	FILE_BYTES, FileOp, JsEngine, Platform, STORAGE_IN_FLIGHT, ScriptError, StorageError,
	StorageOp, Time,
};
use serde_json::Value;

use crate::device::reply;

/// JS 由来のデータを検査してから、ホストが所有する型に変換する。
fn operation(args: &[Value]) -> Result<StorageOp, StorageError> {
	let strings = |i: usize| {
		args.get(i)
			.and_then(Value::as_str)
			.ok_or(StorageError::Invalid)
	};
	let method = strings(0)?;

	if method == "listFiles" && args.len() == 1 {
		return Ok(StorageOp::File(FileOp::List));
	}

	let key = strings(1)?;
	let file = match (method, args.len()) {
		("readText" | "readBytes" | "removeFile", 2) => {
			FileOp::validate_text(key, "")?;

			match method {
				"readText" => FileOp::Read(key.to_owned()),
				"readBytes" => FileOp::ReadBytes(key.to_owned()),
				_ => FileOp::Remove(key.to_owned()),
			}
		}
		("writeBytes" | "overwriteBytes", 3) => {
			let source = strings(2)?;

			// 復号する前に大きさを確かめ、上限を超えるメモリを確保しない。
			if source.len() > FILE_BYTES.div_ceil(3) * 4 {
				return Err(StorageError::TooLarge);
			}

			let file = FileOp::WriteBytes {
				name: key.to_owned(),
				data: BASE64_STANDARD
					.decode(source)
					.map_err(|_| StorageError::Invalid)?,
				overwrite: method == "overwriteBytes",
			};

			file.validate()?;
			file
		}
		("compareAndSwapText", 4) => {
			let text = strings(2)?;
			let expected = (!args[3].is_null()).then(|| strings(3)).transpose()?;

			FileOp::validate_text(key, text)?;
			FileOp::validate_text(key, expected.unwrap_or_default())?;
			FileOp::CompareAndSwap {
				name: key.to_owned(),
				expected: expected.map(str::to_owned),
				text: text.to_owned(),
			}
		}
		("writeText" | "overwriteText", 3) => {
			let text = strings(2)?;

			FileOp::validate_text(key, text)?;
			FileOp::Write {
				name: key.to_owned(),
				text: text.to_owned(),
				overwrite: method == "overwriteText",
			}
		}
		_ => return settings(method, key, args),
	};

	Ok(StorageOp::File(file))
}

/// 辞書の操作はファイル名とは異なる規則で検査する。
fn settings(method: &str, key: &str, args: &[Value]) -> Result<StorageOp, StorageError> {
	let value = if method == "set" {
		args.get(2)
			.and_then(Value::as_str)
			.ok_or(StorageError::Invalid)?
	} else {
		""
	};

	StorageOp::validate_pair(key, value)?;

	match (method, args.len()) {
		("get", 2) => Ok(StorageOp::Get(key.to_owned())),
		("set", 3) => Ok(StorageOp::Set(key.to_owned(), value.to_owned())),
		("remove", 2) => Ok(StorageOp::Remove(key.to_owned())),
		_ => Err(StorageError::Invalid),
	}
}

/// 一件を受理する。拒否の場合は待機を始めず呼び出し元に理由を伝える。
pub(super) fn request(
	platform: &mut impl Platform,
	js: &mut impl JsEngine,
	id: u64,
	args: &[Value],
) -> Result<(), ScriptError> {
	if id == 0 || id > (1 << 53) - 1 {
		return Ok(());
	}

	if let [Value::String(method)] = args
		&& method == "cancel"
	{
		if let Some(store) = platform.storage() {
			store.cancel(id);
		}

		return Ok(());
	}

	let result = operation(args).and_then(|op| {
		platform
			.storage()
			.ok_or(StorageError::Unavailable)?
			.submit(id, op)
	});

	if let Err(error) = result {
		reply(js, platform.now(), id, Err(error))?;
	}

	Ok(())
}

/// 作業中だけ短いタイマーを登録し、連続する再描画で完了確認を先延ばしにしない。
pub(super) fn next_wake(platform: &mut impl Platform, scheduled: Option<Time>) -> Option<Time> {
	if platform.storage()?.pending() {
		Some(scheduled.unwrap_or_else(|| platform.now() + 4.0))
	} else {
		None
	}
}

/// 一度に処理する件数を制限し、受け取った結果を順番に通知する。
pub(super) fn poll(
	platform: &mut impl Platform,
	js: &mut impl JsEngine,
) -> Result<(), ScriptError> {
	for _ in 0..STORAGE_IN_FLIGHT {
		let Some((id, result)) = platform.storage().and_then(|store| store.poll()) else {
			break;
		};

		reply(js, platform.now(), id, result)?;
	}

	Ok(())
}
