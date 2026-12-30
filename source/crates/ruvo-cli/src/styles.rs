//! Engine が読めない CSS を、端末やブラウザのログを開かなくても直せる形で表示する。

use std::fmt;
use std::fs;
use std::path::Path;

use ruvo_engine::css::sheet::{Warning, parse_sheet};
use ruvo_protocol::Style;

/// Engine がプロパティ名を知らないときの警告の書き出し。
const UNKNOWN_PROPERTY: &str = "Unsupported property: ";

/// 警告の種類ごとのコードと解決方法を返す。
fn classify(message: &str) -> (&'static str, &'static str) {
	if message.starts_with(UNKNOWN_PROPERTY) {
		(
			"RUVO-CSS-001",
			"Fix the spelling or replace it with a supported property.",
		)
	} else if message.starts_with("Unsupported value") {
		("RUVO-CSS-002", "Replace it with a supported value or unit.")
	} else if message.starts_with("Unsupported selector") {
		("RUVO-CSS-003", "Use a class or a supported pseudo-class.")
	} else if message.starts_with("Unsupported rule")
		|| message.starts_with("Unsupported condition")
	{
		(
			"RUVO-CSS-004",
			"Replace it with a supported at-rule and condition.",
		)
	} else {
		(
			"RUVO-CSS-005",
			"Check for missing parentheses, colons or semicolons.",
		)
	}
}

/// 名前を持つプロパティを Engine が知っているかを、実際に読ませて確かめる。
/// `initial` などの共通の値はどんな名前でも別の扱いになるので、数値を使う。
fn is_known(name: &str) -> bool {
	let sheet = parse_sheet(&format!("a {{ {name}: 0; }}"));

	!sheet
		.warnings
		.iter()
		.any(|w| w.message.starts_with(UNKNOWN_PROPERTY))
}

/// 1 文字の抜け、余り、打ち間違い、隣との入れ替わりを直した名前を探す。
/// Engine に読ませて確かめるので、対応するプロパティの一覧をここに写さずに済む。
fn suggest(name: &str) -> Option<String> {
	// 長すぎる名前は打ち間違いではないので、候補を作らない。
	if !name.is_ascii() || name.len() > 40 || name.starts_with("--") {
		return None;
	}

	let letters = || (b'a'..=b'z').chain(*b"-").map(char::from);
	// 独自プロパティを除き、位置・挿入・置換・交換・削除の順で最初の一致まで調べる。
	let known = |s: &String| !s.starts_with('-') && !s.is_empty() && is_known(s);

	for at in 0..=name.len() {
		let (head, tail) = name.split_at(at);
		let insert = letters().map(|letter| format!("{head}{letter}{tail}"));
		let replace = letters()
			.filter_map(|letter| tail.get(1..).map(|rest| format!("{head}{letter}{rest}")));
		let swap = std::iter::once_with(|| {
			(tail.len() > 1).then(|| format!("{head}{}{}{}", &tail[1..2], &tail[..1], &tail[2..]))
		})
		.flatten();
		let remove =
			std::iter::once_with(|| tail.get(1..).map(|rest| format!("{head}{rest}"))).flatten();

		if let Some(found) = insert.chain(replace).chain(swap).chain(remove).find(known) {
			return Some(found);
		}
	}

	None
}

/// 1 件の CSS の警告。端末の表示と機械向けの出力で同じ内容を使う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssWarning {
	/// プロジェクトのルートから見た CSS の id。
	pub file: String,
	/// 1 から数える行。
	pub line: u32,
	pub code: &'static str,
	pub message: String,
	pub solution: &'static str,
	/// 該当行。読めなければ空にする。
	pub source_line: Option<String>,
	/// 打ち間違いと考えられるときの正しいプロパティ名。
	pub suggestion: Option<String>,
}

impl fmt::Display for CssWarning {
	/// 場所、該当行、候補、解決方法の順に並べる。
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(
			f,
			"Warning {}:{} {} {}",
			self.file, self.line, self.code, self.message
		)?;

		if let Some(line) = &self.source_line {
			write!(f, "\n    {line}")?;
		}

		if let Some(candidate) = &self.suggestion {
			write!(f, "\n  Did you mean this property: {candidate}")?;
		}

		write!(
			f,
			"\n  How to fix: {} (\"CSS warnings\" in docs/cli.md)",
			self.solution
		)
	}
}

/// Engine の警告に、コード、該当行、候補を足す。
fn describe(id: &str, source: &str, warning: &Warning) -> CssWarning {
	let (code, solution) = classify(&warning.message);
	let source_line = (warning.line as usize)
		.checked_sub(1)
		.and_then(|index| source.lines().nth(index))
		.map(|line| line.trim().chars().take(100).collect());
	let suggestion = warning
		.message
		.strip_prefix(UNKNOWN_PROPERTY)
		.and_then(suggest);

	CssWarning {
		file: id.to_string(),
		line: warning.line,
		code,
		message: warning.message.clone(),
		solution,
		source_line,
		suggestion,
	}
}

/// Engine と同じ読み取りで警告を集める。コンパイラは行を保つので、行番号は元のファイルと一致する。
pub fn warnings(root: &Path, styles: &[Style]) -> Vec<CssWarning> {
	let mut found = Vec::new();

	for style in styles {
		let parsed = parse_sheet(&style.css).warnings;

		if parsed.is_empty() {
			continue;
		}

		// CSS Modules は別名に書き換わるので、手元のファイルがあればそちらの行を見せる。
		let source = fs::read_to_string(root.join(&style.id)).unwrap_or_else(|_| style.css.clone());

		for warning in &parsed {
			found.push(describe(&style.id, &source, warning));
		}
	}

	found
}

/// 標準出力は JSON に使うので、標準エラーに出す。
pub fn report(root: &Path, styles: &[Style]) {
	for warning in warnings(root, styles) {
		eprintln!("{warning}");
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// ファイルが無いときに、渡した CSS だけから警告を組み立てる。
	fn check(css: &str) -> Vec<String> {
		let style = Style {
			id: "src/App.css".into(),
			css: css.into(),
		};

		warnings(Path::new("存在しないフォルダ"), &[style])
			.iter()
			.map(ToString::to_string)
			.collect()
	}

	/// 読める宣言では何も出さない。
	#[test]
	fn supported_css_is_silent() {
		assert!(check("text { color: red; }").is_empty());
	}

	/// 仕様書 33 章の例のように、行と綴りの候補を示す。
	#[test]
	fn suggests_property_name() {
		let found = check("text {\n\tbackgroud-color: red;\n}");

		assert_eq!(found.len(), 1);
		assert!(
			found[0].starts_with("Warning src/App.css:2 RUVO-CSS-001 "),
			"{found:?}"
		);
		assert!(
			found[0].contains("\n    backgroud-color: red;\n"),
			"{found:?}"
		);
		assert!(
			found[0].contains("Did you mean this property: background-color\n"),
			"{found:?}"
		);
	}

	/// 打ち間違いの種類が違っても直し、似た名前がなければ候補を出さない。
	#[test]
	fn suggestion_edits() {
		for (wrong, right) in [("colr", "color"), ("widht", "width"), ("heigth", "height")] {
			assert_eq!(suggest(wrong).as_deref(), Some(right), "{wrong}");
		}

		assert_eq!(suggest("column-count"), None);
	}

	/// 値、セレクター、@ ルールはそれぞれ別のコードにする。
	#[test]
	fn codes_by_kind() {
		for (css, code) in [
			("text { color: banana; }", "RUVO-CSS-002"),
			("text::first-line { color: red; }", "RUVO-CSS-003"),
			("@page { margin: 0; }", "RUVO-CSS-004"),
		] {
			let found = check(css);

			assert!(found[0].contains(code), "{css} {found:?}");
		}
	}
}
