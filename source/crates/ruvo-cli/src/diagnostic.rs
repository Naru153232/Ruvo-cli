//! 開発中の画面と端末に、同じ変換エラーと該当行を表示する。

use std::fmt::Write;
use std::fs;
use std::path::Path;

use ruvo_compiler::{Diagnostic, Diagnostics};

/// 最初の診断を開発画面に収まる長さに整える。全件は CLI 側で読める。
pub fn describe(root: &Path, diagnostics: &Diagnostics) -> String {
	let Some(first) = diagnostics.0.first() else {
		return String::new();
	};
	let mut text = format!("{} {}", code(first), first.file);

	if let Some(line) = first.line {
		let _ = write!(text, ":{line}");

		if let Some(column) = first.column {
			let _ = write!(text, ":{column}");
		}
	}

	let _ = write!(
		text,
		"\n{}",
		first.message.chars().take(600).collect::<String>()
	);

	if let Some(context) = excerpt(root, first) {
		let _ = write!(text, "\n{context}");
	}

	if let Some(hint) = hint(first) {
		let _ = write!(text, "\n{hint}");
	}

	if diagnostics.0.len() > 1 {
		let _ = write!(
			text,
			"\nSee the terminal for {} more.",
			diagnostics.0.len() - 1
		);
	}

	text
}

/// プロジェクト内のソースだけを読み、対象位置を中心に最大 100 文字を切り取る。
fn excerpt(root: &Path, error: &Diagnostic) -> Option<String> {
	let line = error.line?.checked_sub(1)? as usize;
	let path = root.join(&error.file).canonicalize().ok()?;

	if !path.starts_with(root.canonicalize().ok()?)
		|| !path.is_file()
		|| !matches!(
			path.extension()?.to_str()?,
			"tsx" | "ts" | "js" | "jsx" | "css"
		) {
		return None;
	}

	let source = fs::read_to_string(path).ok()?;
	let content = source.lines().nth(line)?;
	let column = error.column.unwrap_or(1).saturating_sub(1) as usize;
	let start = column.saturating_sub(50);
	let visible = content.chars().skip(start).take(100).collect::<String>();
	let before = visible
		.chars()
		.take(column - start)
		.map(|c| if c == '\t' { '\t' } else { ' ' })
		.collect::<String>();

	Some(format!("{visible}\n{before}^"))
}

/// 仕様書 33 章のエラーコード。型のエラーは TypeScript の番号を引き継ぐ。
pub fn code(error: &Diagnostic) -> String {
	let message = error.message.as_str();

	if let Some(number) = message
		.strip_prefix("TS")
		.and_then(|rest| rest.split(' ').next())
		.filter(|number| !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()))
	{
		return format!("RUVO-TS-{number}");
	}

	if message.starts_with("invalid CSS") || message.starts_with("@import") {
		"RUVO-CSS-100".to_string()
	} else if message.contains("cannot find") || message.contains("cannot @import") {
		"RUVO-BUILD-001".to_string()
	} else {
		"RUVO-BUILD-000".to_string()
	}
}

/// 診断コードに応じ、原因に沿った修正のヒントを付ける。
fn hint(error: &Diagnostic) -> Option<&'static str> {
	let message = error.message.as_str();

	if message.starts_with("TS2322 ") || message.starts_with("TS2345 ") {
		Some("Check the type of the value you pass and the one that receives it.")
	} else if message.starts_with("TS2307 ") || message.contains("cannot find") {
		Some("Check the import path and the letter case of file names.")
	} else if message.starts_with("TS1005 ") || message.starts_with("invalid CSS") {
		Some("Check for unmatched brackets or missing separators.")
	} else {
		None
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 関係のないファイルを表示せず、修正箇所だけを示す。
	#[test]
	fn excerpt_is_inside_project() {
		let tmp = tempfile::tempdir().unwrap();
		let root = tmp.path().join("app");

		fs::create_dir(&root).unwrap();
		fs::write(
			root.join("page.ts"),
			"const t = '値';\nconst x: number = t;",
		)
		.unwrap();
		fs::write(tmp.path().join("other.ts"), "outside\noutside").unwrap();
		let mut error = Diagnostic {
			file: "page.ts".to_string(),
			line: Some(2),
			column: Some(7),
			message: "TS2322 type".into(),
		};
		let text = describe(&root, &Diagnostics(vec![error.clone()]));

		assert!(text.contains("page.ts:2:7"));
		assert!(text.contains("const x: number = t;\n      ^"));
		assert!(text.contains("Check the type"));
		error.file = "../other.ts".into();
		assert!(excerpt(&root, &error).is_none());
	}
}
