//! `--json` を指定した check、lint、test、build の結果と診断。
//!
//! 標準出力には 1 つの JSON だけを書き、途中経過は標準エラーに出す。

use std::fmt;
use std::path::Path;

use ruvo_compiler::{Diagnostic, Diagnostics};
use serde_json::{Value, json};

use crate::diagnostic::code;

/// TypeScript の型検査の失敗。表示用の出力と、位置を分けた診断を持つ。
#[derive(Debug)]
pub struct TypeErrors {
	pub output: String,
	pub(crate) diagnostics: Vec<Diagnostic>,
}

impl fmt::Display for TypeErrors {
	/// 詳細は先に出力するので、ここでは次の行動だけを示す。
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str("TypeScript type check failed. Fix the places shown above")
	}
}

impl std::error::Error for TypeErrors {}

impl TypeErrors {
	/// `--pretty false` の出力を読み取る。字下げした行は直前の説明の続きとする。
	pub fn parse(root: &Path, output: String) -> Self {
		let mut diagnostics: Vec<Diagnostic> = Vec::new();

		for line in output.lines() {
			if line.starts_with(' ') {
				if let Some(last) = diagnostics.last_mut() {
					last.message.push('\n');
					last.message.push_str(line.trim());
				}

				continue;
			}

			if let Some(diagnostic) = type_error(root, line) {
				diagnostics.push(diagnostic);
			}
		}

		Self {
			output,
			diagnostics,
		}
	}
}

/// `file(行,列): error TS番号: 説明` か、場所のない `error TS番号: 説明` を読む。
fn type_error(root: &Path, line: &str) -> Option<Diagnostic> {
	let (place, rest) = match line.split_once("): error TS") {
		Some((place, rest)) => (Some(place), rest),
		None => (None, line.strip_prefix("error TS")?),
	};
	let (number, message) = rest.split_once(": ")?;
	let mut diagnostic = Diagnostic {
		file: String::new(),
		line: None,
		column: None,
		message: format!("TS{number} {message}"),
	};

	if let Some((file, position)) = place.and_then(|place| place.rsplit_once('(')) {
		let (row, column) = position.split_once(',')?;

		diagnostic.file = relative(root, file);
		diagnostic.line = row.parse().ok();
		diagnostic.column = column.parse().ok();
	}

	Some(diagnostic)
}

/// TypeScript は実行場所からのパスを出すので、プロジェクトからのパスにそろえる。
fn relative(root: &Path, file: &str) -> String {
	Path::new(file)
		.canonicalize()
		.ok()
		.and_then(|path| {
			path.strip_prefix(root)
				.ok()
				.map(|path| path.to_string_lossy().replace('\\', "/"))
		})
		.unwrap_or_else(|| file.to_owned())
}

/// 成功した結果を出力する。`fields` はコマンドごとの追加の項目。
pub fn success(command: &str, fields: Value) {
	let mut result = json!({"ok": true, "command": command, "diagnostics": []});

	if let (Some(result), Value::Object(fields)) = (result.as_object_mut(), fields) {
		result.extend(fields);
	}

	println!("{result}");
}

/// 失敗した結果を出力する。ソースに原因がない失敗は `diagnostics` が空になる。
pub fn failure(command: &str, error: &anyhow::Error) {
	let diagnostics: &[Diagnostic] = if let Some(types) = error.downcast_ref::<TypeErrors>() {
		&types.diagnostics
	} else if let Some(compiled) = error.downcast_ref::<Diagnostics>() {
		&compiled.0
	} else {
		&[]
	};
	let rows: Vec<Value> = diagnostics
		.iter()
		.map(|diagnostic| {
			json!({
				"file": diagnostic.file,
				"line": diagnostic.line,
				"column": diagnostic.column,
				"code": code(diagnostic),
				"message": diagnostic.message,
			})
		})
		.collect();

	println!(
		"{}",
		json!({
			"ok": false,
			"command": command,
			"error": format!("{error:#}"),
			"diagnostics": rows,
		})
	);
}
