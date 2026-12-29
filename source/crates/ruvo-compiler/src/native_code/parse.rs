//! ネイティブコードから、TS に公開する関数の宣言だけを読む。
//!
//! 公開の印は言語ごとに普段の書き方に合わせる。
//! - Swift と Java: `public`
//! - Kotlin: `private` などを付けない関数
//! - C++: `RUVO_EXPORT`
//!
//! 対象は、ファイルと同じ名前のクラスの中と、クラスの外 (Java を除く) に書かれた関数。

use super::clean::{self, Conditions, clean};
use super::{NativeFunction, NativeLanguage, NativeParameter, NativeType, decl, types};

/// 位置と説明。
type Problem = (usize, String);

/// 一つのファイルから読んだ内容。
pub(super) struct Parsed {
	pub package: Option<String>,
	/// `@file:JvmName` の名前。
	pub file_class: Option<String>,
	pub functions: Vec<NativeFunction>,
	/// 同じファイルの構造体と列挙型。
	pub types: Vec<NativeType>,
	/// ファイルと同じ名前の型が、ネイティブの UI 部品か。
	pub view: bool,
}

/// `{` から `}` まで。
struct Scope {
	/// `{` の前にある宣言の始まり。
	header: usize,
	open: usize,
	close: usize,
	depth: usize,
}

/// 英数字と `_` だけの名前か。
pub(super) fn is_identifier(text: &str) -> bool {
	text.bytes()
		.next()
		.is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
		&& text.bytes().all(is_word)
}

pub(super) fn is_word(byte: u8) -> bool {
	byte.is_ascii_alphanumeric() || byte == b'_'
}

/// TS の宣言の名前に使えない語か。
pub(super) fn is_reserved(name: &str) -> bool {
	const WORDS: &[&str] = &[
		"arguments",
		"await",
		"break",
		"case",
		"catch",
		"class",
		"const",
		"continue",
		"debugger",
		"default",
		"delete",
		"do",
		"else",
		"enum",
		"eval",
		"export",
		"extends",
		"false",
		"finally",
		"for",
		"function",
		"if",
		"implements",
		"import",
		"in",
		"instanceof",
		"interface",
		"let",
		"new",
		"null",
		"package",
		"private",
		"protected",
		"public",
		"return",
		"static",
		"super",
		"switch",
		"this",
		"throw",
		"true",
		"try",
		"typeof",
		"var",
		"void",
		"while",
	];

	WORDS.contains(&name) || matches!(name, "with" | "yield")
}

/// 公開された関数がないときの説明。
pub(super) fn missing(language: NativeLanguage, name: &str) -> String {
	let example = match language {
		NativeLanguage::Swift => {
			format!("public func hello() -> String {{ ... }} inside or outside class {name}")
		}
		NativeLanguage::Kotlin => {
			format!("fun hello(): String {{ ... }} inside or outside class {name}")
		}
		NativeLanguage::Java => {
			format!("public String hello() {{ ... }} inside public class {name}")
		}
		NativeLanguage::Cpp => "RUVO_EXPORT std::string hello() { ... }".to_owned(),
	};

	format!("No function callable from TS. Write it like {example}")
}

/// 宣言を読む。位置は `source` のバイト数で返す。
pub(super) fn read(language: NativeLanguage, name: &str, source: &str) -> Result<Parsed, Problem> {
	let text = clean(language, source);
	let scopes = scopes(&text);
	let mut types = decl::read(language, source);
	// 部品のクラスの公開の関数は、TS から呼ぶものではない。
	let view = is_view(language, &text, &scopes, name);
	// 部品のクラス自身は、TS の型にしない。
	if view {
		types.retain(|item| item.name != name);
	}

	let known: Vec<String> = types.iter().map(|item| item.name.clone()).collect();
	let known = known.as_slice();
	let mut functions = match language {
		_ if view => Vec::new(),
		NativeLanguage::Swift => keyword_functions(&text, &scopes, name, "func", known)?,
		NativeLanguage::Kotlin => keyword_functions(&text, &scopes, name, "fun", known)?,
		NativeLanguage::Java => java_functions(&text, &scopes, name, known)?,
		NativeLanguage::Cpp => cpp_functions(&text, &scopes, known)?,
	};

	for function in &functions {
		let name = &function.name;

		if !is_identifier(name) || name.starts_with('_') || name.len() > 64 {
			return Err((
				function.offset,
				format!(
					"{name} cannot be called from TS. Use an alphanumeric name starting with a letter"
				),
			));
		}

		if is_reserved(name) || name == "onEvent" {
			return Err((
				function.offset,
				format!("{name} collides with a name used in TS. Use a different name"),
			));
		}
	}

	mark_conditions(language, &text, &mut functions);

	let package = matches!(language, NativeLanguage::Java | NativeLanguage::Kotlin)
		.then(|| package(&text))
		.flatten();

	Ok(Parsed {
		package,
		file_class: (language == NativeLanguage::Kotlin)
			.then(|| clean::file_class(source))
			.flatten(),
		functions,
		types,
		view,
	})
}

/// `#if` の枝の中の関数に、その条件を付ける。
fn mark_conditions(language: NativeLanguage, text: &str, functions: &mut [NativeFunction]) {
	if !matches!(language, NativeLanguage::Swift | NativeLanguage::Cpp) {
		return;
	}

	let conditions = Conditions::read(text);
	let names: Vec<String> = functions.iter().map(|item| item.name.clone()).collect();

	for function in functions {
		let count = names.iter().filter(|name| **name == function.name).count();

		// C++ の条件は、後の `#define` で変わる (二重読み込みの防止など)。一つだけなら写さない。
		if language == NativeLanguage::Cpp && count == 1 {
			continue;
		}

		(function.condition, function.branches) = conditions.at(function.offset);
	}
}

/// Swift は `RuvoComponent`、Java と Kotlin は `NativeView` を継いだ、ファイルと同じ名前のクラス。
fn is_view(language: NativeLanguage, text: &str, scopes: &[Scope], name: &str) -> bool {
	let base = match language {
		NativeLanguage::Swift => "RuvoComponent",
		NativeLanguage::Kotlin | NativeLanguage::Java => "NativeView",
		// クラスの外の `RUVO_VIEW(名前)` で知らせる。
		NativeLanguage::Cpp => {
			return text.match_indices("RUVO_VIEW(").any(|(offset, mark)| {
				let rest = &text[offset + mark.len()..];

				rest.split(')').next().unwrap_or_default().trim() == name
					&& enclosing(scopes, offset).is_none()
			});
		}
	};

	scopes.iter().filter(|scope| scope.depth == 0).any(|scope| {
		let header = &text[scope.header..scope.open];

		declares(header, name) && words(header).any(|word| word == base)
	})
}

/// 注釈と文字列の中身を、長さと改行を保ったまま空白にする。
pub(super) fn mask(language: NativeLanguage, source: &str) -> String {
	let bytes = source.as_bytes();
	let mut result = bytes.to_vec();
	let nested = matches!(language, NativeLanguage::Swift | NativeLanguage::Kotlin);
	let mut index = 0;

	while index < bytes.len() {
		let rest = &bytes[index..];
		let raw = language == NativeLanguage::Cpp
			&& rest.starts_with(b"R\"")
			&& (index == 0 || !is_word(bytes[index - 1]));
		let hashes = rest.iter().take_while(|byte| **byte == b'#').count();
		let swift_raw =
			language == NativeLanguage::Swift && hashes > 0 && rest.get(hashes) == Some(&b'"');
		// 1'000 のような桁の区切りは文字ではない。
		let letter = rest[0] == b'\''
			&& language != NativeLanguage::Swift
			&& (index == 0 || !is_word(bytes[index - 1]));
		let end = if rest.starts_with(b"//") {
			index + rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len())
		} else if rest.starts_with(b"/*") {
			index + comment(rest, nested)
		} else if raw {
			index + raw_string(rest)
		} else if swift_raw {
			index + swift_raw_string(rest, hashes)
		} else if rest.starts_with(b"\"\"\"") && language != NativeLanguage::Cpp {
			index + quoted(rest, b"\"\"\"", language)
		} else if rest[0] == b'"' {
			index + quoted(rest, b"\"", language)
		} else if letter {
			index + quoted(rest, b"'", language)
		} else {
			index += 1;
			continue;
		};

		for byte in &mut result[index..end] {
			if *byte != b'\n' {
				*byte = b' ';
			}
		}

		index = end;
	}

	// 区切りはすべて ASCII なので、文字の途中では切れない。
	String::from_utf8_lossy(&result).into_owned()
}

/// `/*` から始まる注釈の長さ。
fn comment(text: &[u8], nested: bool) -> usize {
	let mut depth = 1;
	let mut index = 2;

	while index < text.len() {
		if text[index..].starts_with(b"*/") {
			depth -= 1;
			index += 2;

			if depth == 0 {
				return index;
			}
		} else if nested && text[index..].starts_with(b"/*") {
			depth += 1;
			index += 2;
		} else {
			index += 1;
		}
	}

	text.len()
}

/// 引用符から始まる文字列の長さ。埋め込んだ式の中の引用符では終わらせない。
fn quoted(text: &[u8], quote: &[u8], language: NativeLanguage) -> usize {
	let mut index = quote.len();

	while index < text.len() {
		let rest = &text[index..];

		if rest.starts_with(quote) {
			return index + quote.len();
		}

		if language == NativeLanguage::Swift && rest.starts_with(b"\\(") {
			index += 1 + balanced(&rest[1..], b'(', b')');
		} else if language == NativeLanguage::Kotlin && rest.starts_with(b"${") {
			index += 1 + balanced(&rest[1..], b'{', b'}');
		} else if rest[0] == b'\\' {
			index += 2;
		} else if rest[0] == b'\n' && quote.len() == 1 {
			// 閉じ忘れは各言語のコンパイラが知らせる。
			return index;
		} else {
			index += 1;
		}
	}

	text.len()
}

/// `R"区切り(` から始まる C++ の文字列の長さ。
fn raw_string(text: &[u8]) -> usize {
	let Some(open) = text.iter().position(|byte| *byte == b'(') else {
		return text.len();
	};
	let end = [b")", &text[2..open], b"\""].concat();

	text[open..]
		.windows(end.len())
		.position(|part| part == end.as_slice())
		.map_or(text.len(), |found| open + found + end.len())
}

/// `#"` から始まる Swift の文字列の長さ。`#"""` の行が続くときだけ、複数行になる。
fn swift_raw_string(text: &[u8], hashes: usize) -> usize {
	let first = text.split(|byte| *byte == b'\n').next().unwrap_or(text);
	let quotes = if first[hashes..].trim_ascii_end() == b"\"\"\"" {
		3
	} else {
		1
	};
	let start = hashes + quotes;
	let end = [&b"\"\"\""[..quotes], &text[..hashes]].concat();

	text[start..]
		.windows(end.len())
		.position(|part| part == end.as_slice())
		.map_or(text.len(), |found| start + found + end.len())
}

/// 先頭の括弧から、対応する括弧までの長さ。
pub(super) fn balanced(text: &[u8], open: u8, close: u8) -> usize {
	let mut depth = 0usize;

	for (index, byte) in text.iter().enumerate() {
		if *byte == open {
			depth += 1;
		} else if *byte == close {
			depth = depth.saturating_sub(1);

			if depth == 0 {
				return index + 1;
			}
		}
	}

	text.len()
}

/// 波括弧の対応を調べる。
fn scopes(text: &str) -> Vec<Scope> {
	let mut found: Vec<Scope> = Vec::new();
	let mut stack = Vec::new();
	let mut header = 0;

	for (index, byte) in text.bytes().enumerate() {
		match byte {
			b'{' => {
				stack.push(found.len());
				found.push(Scope {
					header,
					open: index,
					close: text.len(),
					depth: stack.len() - 1,
				});
				header = index + 1;
			}
			b'}' => {
				if let Some(scope) = stack.pop() {
					found[scope].close = index;
				}

				header = index + 1;
			}
			b';' => header = index + 1,
			_ => {}
		}
	}

	found
}

/// 名前と記号に分ける。
fn words(text: &str) -> impl Iterator<Item = &str> {
	text.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
		.filter(|word| !word.is_empty())
}

/// 宣言が、指定した名前の型を作るか。
fn declares(header: &str, name: &str) -> bool {
	let words: Vec<&str> = words(header).collect();

	words.windows(2).any(|pair| {
		matches!(
			pair[0],
			"class" | "struct" | "enum" | "actor" | "extension" | "object"
		) && pair[1] == name
	})
}

/// `position` を囲む一番内側の括弧。
fn enclosing(scopes: &[Scope], position: usize) -> Option<&Scope> {
	scopes
		.iter()
		.filter(|scope| scope.open < position && position < scope.close)
		.max_by_key(|scope| scope.open)
}

/// 関数の前に並ぶ修飾子。`@objc(name)` のような注釈は読み飛ばす。
fn modifiers(text: &str, end: usize) -> Vec<&str> {
	const KNOWN: &[&str] = &[
		"public",
		"open",
		"private",
		"fileprivate",
		"internal",
		"protected",
		"package",
		"static",
		"class",
		"final",
		"override",
		"mutating",
		"nonmutating",
		"nonisolated",
		"suspend",
		"inline",
		"operator",
		"infix",
		"tailrec",
		"external",
		"abstract",
		"actual",
	];
	let mut found = Vec::new();
	let mut rest = text[..end].trim_end();

	loop {
		let bytes = rest.as_bytes();
		let mut start = rest.len();

		// 注釈の引数。
		if rest.ends_with(')') {
			let Some(open) = rest.rfind('(') else {
				break;
			};

			start = open;
		}

		while start > 0 && is_word(bytes[start - 1]) {
			start -= 1;
		}

		let word = &rest[start..];

		if start > 0 && bytes[start - 1] == b'@' {
			rest = rest[..start - 1].trim_end();
		} else if KNOWN.contains(&word) {
			found.push(word);
			rest = rest[..start].trim_end();
		} else {
			break;
		}
	}

	found
}

/// `func` と `fun` で始まる関数を読む。
fn keyword_functions(
	text: &str,
	scopes: &[Scope],
	name: &str,
	keyword: &str,
	known: &[String],
) -> Result<Vec<NativeFunction>, Problem> {
	let swift = keyword == "func";
	let bytes = text.as_bytes();
	let mut found = Vec::new();

	for (offset, _) in text.match_indices(keyword) {
		let after = offset + keyword.len();
		let alone = (offset == 0 || !is_word(bytes[offset - 1]))
			&& bytes
				.get(after)
				.is_some_and(|byte| byte.is_ascii_whitespace());

		if !alone {
			continue;
		}

		let scope = enclosing(scopes, offset);
		let owner = scope.map(|scope| &text[scope.header..scope.open]);

		if scope.is_some_and(|scope| scope.depth > 0)
			|| owner.is_some_and(|header| !declares(header, name))
		{
			continue;
		}

		let modifiers = modifiers(text, offset);
		let hidden = ["private", "fileprivate", "internal", "protected"]
			.iter()
			.any(|word| modifiers.contains(word));
		let shown = !swift || modifiers.contains(&"public") || modifiers.contains(&"open");

		if hidden || !shown {
			continue;
		}

		let start = after + (text[after..].len() - text[after..].trim_start().len());

		// Kotlin の `fun interface` は型の宣言で、`fun (` は名前のない関数。
		let next = words(&text[start..]).next();

		if !swift && (next == Some("interface") || text[start..].starts_with('(')) {
			continue;
		}

		if text[start..].starts_with('<') {
			return Err((
				offset,
				"Functions with type parameters cannot be called from TS".into(),
			));
		}

		let open = text[start..]
			.find('(')
			.map(|index| start + index)
			.ok_or_else(|| (offset, "Cannot read the function arguments".to_owned()))?;
		let title = text[start..open].trim();

		// Kotlin の拡張関数は受け手が要る。Swift の演算子は名前がない。
		if title.contains(['.', '<']) {
			return Err((
				offset,
				"Extension functions and functions with type parameters cannot be called from TS"
					.into(),
			));
		}

		let close = open + balanced(&bytes[open..], b'(', b')');
		let inner = &text[open + 1..close.saturating_sub(1).max(open + 1)];
		let parameters = types::split(inner, ',')
			.into_iter()
			.filter(|item| !item.is_empty())
			.map(|item| parameter(item, swift, known).map_err(|message| (offset, message)))
			.collect::<Result<Vec<_>, _>>()?;
		let (result, result_ts) =
			result(&text[close..], swift, known).map_err(|message| (offset, message))?;

		found.push(NativeFunction {
			name: title.trim_matches('`').to_owned(),
			parameters,
			result,
			result_ts,
			is_static: modifiers.contains(&"static") || modifiers.contains(&"class"),
			top_level: scope.is_none(),
			condition: None,
			branches: Vec::new(),
			offset,
		});
	}

	Ok(found)
}

/// `label name: Type = value` を読む。
fn parameter(text: &str, swift: bool, known: &[String]) -> Result<NativeParameter, String> {
	let (names, rest) = text
		.split_once(':')
		.ok_or_else(|| format!("Cannot read the type of argument {text}"))?;
	let source_type = types::split(rest, '=')
		.first()
		.copied()
		.unwrap_or_default()
		.to_owned();
	let names: Vec<&str> = names.split_whitespace().collect();
	let name = names.last().copied().unwrap_or_default().trim_matches('`');
	let label = match names.first() {
		Some(&"_") | None => None,
		Some(first) if swift => Some((*first).to_owned()),
		Some(_) => None,
	};

	if names.contains(&"vararg") || source_type.ends_with("...") {
		return Err(format!(
			"Variadic argument {name} cannot be used. Use an array"
		));
	}

	let language = if swift {
		NativeLanguage::Swift
	} else {
		NativeLanguage::Kotlin
	};
	let ts = match types::callback(language, &source_type, known) {
		Some(ts) => ts?,
		None if swift => types::swift(&source_type, known)?,
		None => types::jvm(&source_type, known)?,
	};

	Ok(NativeParameter {
		name: name.to_owned(),
		label,
		source_type,
		ts,
	})
}

/// 引数の後に書かれた戻り値の型を読む。
fn result(after: &str, swift: bool, known: &[String]) -> Result<(Option<String>, String), String> {
	if swift {
		let head = after.split(['{', '}']).next().unwrap_or(after);
		let Some((before, rest)) = head.split_once("->") else {
			return Ok((None, "void".into()));
		};
		let plain = words(before).all(|word| {
			matches!(
				word,
				"async" | "throws" | "rethrows" | "Error" | "Never" | "any"
			)
		});

		// 次の関数の矢印を読まない。
		if !plain && !before.contains("throws(") {
			return Ok((None, "void".into()));
		}

		let kind = rest.split(" where ").next().unwrap_or(rest).trim();
		let ts = types::swift(kind, known)?;

		return Ok(((ts != "void").then(|| kind.to_owned()), ts));
	}

	let after = after.trim_start();
	let Some(rest) = after.strip_prefix(':') else {
		// `= 式` だけの関数は、書かれていない型を推測しない。
		return Ok(if after.starts_with('=') {
			(Some("Any".into()), "any".into())
		} else {
			(None, "void".into())
		});
	};
	let end = rest.find(['{', '=', '\n']).unwrap_or(rest.len());
	let kind = rest[..end].trim();
	let ts = types::jvm(kind, known)?;

	Ok(((ts != "void").then(|| kind.to_owned()), ts))
}

/// Java の `public` のメソッドを読む。
fn java_functions(
	text: &str,
	scopes: &[Scope],
	name: &str,
	known: &[String],
) -> Result<Vec<NativeFunction>, Problem> {
	let mut found = Vec::new();

	for scope in scopes.iter().filter(|scope| scope.depth == 1) {
		let owner = enclosing(scopes, scope.open)
			.is_some_and(|owner| declares(&text[owner.header..owner.open], name));
		let header = &text[scope.header..scope.open];
		let words_of: Vec<&str> = words(header).collect();
		let is_type = ["class", "interface", "enum"]
			.iter()
			.any(|word| words_of.contains(word));

		if !owner || is_type || !words_of.contains(&"public") || header.contains('=') {
			continue;
		}

		let Some(open) = header.find('(') else {
			continue;
		};
		let close = open + balanced(&header.as_bytes()[open..], b'(', b')');
		let offset = scope.header + (header.len() - header.trim_start().len());
		let declaration: Vec<&str> = header[..open].split_whitespace().collect();
		let title = declaration.last().copied().unwrap_or_default();
		let kind = declaration[..declaration.len().saturating_sub(1)]
			.iter()
			.filter(|word| {
				!matches!(
					**word,
					"public" | "static" | "final" | "synchronized" | "native" | "strictfp"
				)
			})
			.copied()
			.collect::<Vec<_>>()
			.join(" ");

		// 型のないものはコンストラクター。record は型の宣言。
		if kind.is_empty() || kind == "record" {
			continue;
		}

		if kind.starts_with('<') {
			return Err((
				offset,
				"Methods with type parameters cannot be called from TS".into(),
			));
		}

		let inner = &header[open + 1..close.saturating_sub(1).max(open + 1)];
		let mut parameters = Vec::new();

		for item in types::split(inner, ',') {
			let item = item.strip_prefix("final ").unwrap_or(item).trim();

			if item.is_empty() {
				continue;
			}

			let (kind, name) = item
				.rsplit_once(char::is_whitespace)
				.ok_or_else(|| (offset, format!("Cannot read argument {item}")))?;

			parameters.push(NativeParameter {
				name: name.to_owned(),
				label: None,
				source_type: kind.trim().to_owned(),
				ts: types::callback(NativeLanguage::Java, kind, known)
					.unwrap_or_else(|| types::jvm(kind, known))
					.map_err(|message| (offset, message))?,
			});
		}

		let result_ts = types::jvm(&kind, known).map_err(|message| (offset, message))?;

		found.push(NativeFunction {
			name: title.to_owned(),
			parameters,
			result: (result_ts != "void").then(|| kind.clone()),
			result_ts,
			is_static: words_of.contains(&"static"),
			top_level: false,
			condition: None,
			branches: Vec::new(),
			offset,
		});
	}

	Ok(found)
}

/// `RUVO_EXPORT` を付けた C++ の関数を読む。
fn cpp_functions(
	text: &str,
	scopes: &[Scope],
	known: &[String],
) -> Result<Vec<NativeFunction>, Problem> {
	const MARK: &str = "RUVO_EXPORT";
	let mut found = Vec::new();

	for (offset, _) in text.match_indices(MARK) {
		let after = &text[offset + MARK.len()..];

		if !after.starts_with(char::is_whitespace) {
			continue;
		}

		if enclosing(scopes, offset).is_some() {
			return Err((
				offset,
				"Put RUVO_EXPORT on functions outside classes and namespaces".into(),
			));
		}

		let open = after
			.find('(')
			.ok_or_else(|| (offset, "Cannot read the function arguments".to_owned()))?;
		let close = open + balanced(&after.as_bytes()[open..], b'(', b')');
		let head = after[..open].trim();
		let start = head
			.rfind(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
			.map_or(0, |index| index + 1);
		let (kind, title) = (head[..start].trim(), &head[start..]);

		if kind.is_empty() || title.is_empty() {
			return Err((
				offset,
				"Cannot read the return type and name of the function".into(),
			));
		}

		let inner = &after[open + 1..close.saturating_sub(1).max(open + 1)];
		let mut parameters = Vec::new();

		for item in types::split(inner, ',') {
			let item = types::split(item, '=').first().copied().unwrap_or_default();

			if item.is_empty() || item == "void" {
				continue;
			}

			let start = item
				.rfind(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
				.map_or(0, |index| index + 1);
			let (kind, name) = (item[..start].trim(), &item[start..]);

			if kind.is_empty() || name.is_empty() {
				return Err((offset, format!("Give argument {item} a type and a name")));
			}

			parameters.push(NativeParameter {
				name: name.to_owned(),
				label: None,
				source_type: kind.to_owned(),
				ts: types::callback(NativeLanguage::Cpp, kind, known)
					.unwrap_or_else(|| types::cpp(kind, known))
					.map_err(|message| (offset, message))?,
			});
		}

		let result_ts = types::cpp(kind, known).map_err(|message| (offset, message))?;

		found.push(NativeFunction {
			name: title.to_owned(),
			parameters,
			result: (result_ts != "void").then(|| kind.to_owned()),
			result_ts,
			is_static: true,
			top_level: true,
			condition: None,
			branches: Vec::new(),
			offset,
		});
	}

	Ok(found)
}

/// `package` の行を読む。
fn package(text: &str) -> Option<String> {
	let line = text
		.lines()
		.map(str::trim)
		.find_map(|line| line.strip_prefix("package "))?;
	let name = line.trim_end_matches(';').trim();

	(!name.is_empty()).then(|| name.to_owned())
}
