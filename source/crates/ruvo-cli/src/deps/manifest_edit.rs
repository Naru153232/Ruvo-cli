//! package.json の SDK 指定と管理方法だけを編集し、他の値・並び順・空白を保つ。

use std::fs;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

use super::MARKER;

/// 値の元の表記を借りる。対象のキーが重複していれば、曖昧な書き換えをせず失敗する。
#[derive(Deserialize)]
struct Manifest<'a> {
	#[serde(borrow)]
	dependencies: Dependencies<'a>,
	#[serde(borrow, default, rename = "ruvoSdk", deserialize_with = "present")]
	marker: Option<&'a RawValue>,
}

/// 開発依存や別のオブジェクトにある同名のキーは編集しない。
#[derive(Deserialize)]
struct Dependencies<'a> {
	#[serde(borrow)]
	ruvo: &'a RawValue,
}

/// キーが既にあるときは、null も値として置き換える。
fn present<'de, D: Deserializer<'de>>(reader: D) -> Result<Option<&'de RawValue>, D::Error> {
	<&RawValue>::deserialize(reader).map(Some)
}

/// 入力から借りた JSON 値を、引用符やエスケープを含むバイト範囲に戻す。
fn span(text: &str, field: &RawValue) -> Range<usize> {
	let raw = field.get();
	let start = raw.as_ptr().addr() - text.as_ptr().addr();

	start..start + raw.len()
}

/// 置換後も位置がずれないよう、末尾側の項目から範囲を置き換える。
fn edit(text: &str, wanted: &str) -> Result<String> {
	let package: Manifest<'_> = serde_json::from_str(text).context("Invalid package.json")?;
	let spec = package.dependencies.ruvo;
	let _: String =
		serde_json::from_str(spec.get()).context("dependencies.ruvo must be a string")?;
	let sdk = (span(text, spec), serde_json::to_string(wanted)?);
	let marker = match package.marker {
		Some(field) => (span(text, field), r#""cli""#.to_owned()),
		None => {
			let at = text
				.find('{')
				.context("Expected package.json to be an object")?
				+ 1;
			let tail = &text[at..];
			let space = &tail[..tail.len() - tail.trim_start().len()];

			(at..at, format!(r#"{space}"{MARKER}": "cli","#))
		}
	};
	let mut edits = [sdk, marker];
	let mut result = text.to_owned();

	edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));

	for (range, value) in edits {
		result.replace_range(range, &value);
	}

	Ok(result)
}

/// パッケージ管理の道具を呼ぶ前の変更だけを戻すための記録。
pub(super) struct Change {
	path: PathBuf,
	before: String,
	after: String,
}

impl Change {
	/// 道具や利用者がさらに変更した場合は上書きしない。
	pub(super) fn restore(self) -> Result<()> {
		replace(&self.path, &self.after, &self.before)
	}
}

/// 更新中にファイルを壊さないよう、同じ場所に書き終えてから置き換える。
fn replace(path: &Path, before: &str, after: &str) -> Result<()> {
	let mut next =
		tempfile::NamedTempFile::new_in(path.parent().context("Missing package folder")?)?;

	next.write_all(after.as_bytes())?;
	next.as_file()
		.set_permissions(fs::metadata(path)?.permissions())?;
	ensure!(
		fs::read(path)? == before.as_bytes(),
		"package.json changed during the update"
	);
	next.persist(path)?;
	Ok(())
}

/// 更新前の内容を控えて SDK の指定を合わせる。同一なら書き込まない。
pub(super) fn stage(root: &Path, wanted: &str) -> Result<Option<Change>> {
	let path = root
		.join("package.json")
		.canonicalize()
		.context("Cannot find package.json")?;
	let before = fs::read_to_string(&path).context("Cannot read package.json")?;
	let after = edit(&before, wanted)?;

	if before == after {
		return Ok(None);
	}

	replace(&path, &before, &after)?;
	Ok(Some(Change {
		path,
		before,
		after,
	}))
}

/// 続く処理での巻き戻しが不要なときは、そのまま変更を確定する。
pub(super) fn pin_sdk(root: &Path, wanted: &str) -> Result<()> {
	stage(root, wanted).map(|_| ())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 同じ版の別の依存、アプリ本体、入れ子や開発依存の同名キーを変えない。
	#[test]
	fn edits_only_sdk_fields() -> Result<()> {
		let source = r#"{"version":"0.0.1","dependencies":{"ruvo":"0.0.1","lib":"0.0.1"},"other":{"ruvoSdk":"manual"},"devDependencies":{"ruvo":"0.0.1"},"ruvoSdk":"manual"}"#;
		let expected = r#"{"version":"0.0.1","dependencies":{"ruvo":"next","lib":"0.0.1"},"other":{"ruvoSdk":"manual"},"devDependencies":{"ruvo":"0.0.1"},"ruvoSdk":"cli"}"#;

		assert_eq!(edit(source, "next")?, expected);
		assert_eq!(edit(expected, "next")?, expected);
		Ok(())
	}

	/// 非 ASCII 文字、エスケープ、null、異なるキー順でも正しい範囲だけを変える。
	#[test]
	fn preserves_formatting_and_escaped_keys() -> Result<()> {
		let original = r#"{"名前":"桜","ruvoSdk":null, "dependencies":{"r\u0075vo":"a\/b"}}"#;
		let expected = r#"{"名前":"桜","ruvoSdk":"cli", "dependencies":{"r\u0075vo":"a\"b"}}"#;

		assert_eq!(edit(original, "a\"b")?, expected);
		Ok(())
	}

	/// 採用する変更と取り消す変更を区別し、その後の編集を消さない。
	#[test]
	fn restore_is_conditional() -> Result<()> {
		let root = tempfile::tempdir()?;
		let path = root.path().join("package.json");
		let original = r#"{"dependencies":{"ruvo":"old"}}"#;

		fs::write(&path, original)?;
		stage(root.path(), "next")?.unwrap().restore()?;
		assert_eq!(fs::read_to_string(&path)?, original);

		let saved = stage(root.path(), "next")?.unwrap();
		let edited = r#"{"dependencies":{"ruvo":"other"}}"#;

		fs::write(&path, edited)?;
		assert!(saved.restore().is_err());
		assert_eq!(fs::read_to_string(&path)?, edited);
		Ok(())
	}

	/// 既存ファイルの改行と字下げを引き継ぎ、壊れた入力や重複には手を付けない。
	#[test]
	fn inserts_once_or_leaves_invalid_inputs_untouched() -> Result<()> {
		let root = tempfile::tempdir()?;
		let path = root.path().join("package.json");
		let original = "{\r\n  \"dependencies\": {\"ruvo\": \"1\"}\r\n}";

		fs::write(&path, original)?;
		pin_sdk(root.path(), "2")?;
		pin_sdk(root.path(), "2")?;
		assert_eq!(
			fs::read_to_string(&path)?,
			"{\r\n  \"ruvoSdk\": \"cli\",\r\n  \"dependencies\": {\"ruvo\": \"2\"}\r\n}"
		);

		for bad in [
			"{",
			r#"{"dependencies":{"ruvo":1}}"#,
			r#"{"dependencies":{"ruvo":"1","ruvo":"2"}}"#,
			r#"{"ruvoSdk":"cli","dependencies":{"ruvo":"1"},"ruvoSdk":"manual"}"#,
		] {
			fs::write(&path, bad)?;
			assert!(pin_sdk(root.path(), "2").is_err());
			assert_eq!(fs::read_to_string(&path)?, bad);
		}

		Ok(())
	}
}
