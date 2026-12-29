//! ネイティブの型を TS の型に対応させる。

use super::NativeLanguage;

/// `<`、`(`、`[`、`{` の中を除いて、`separator` で分ける。
pub(super) fn split(text: &str, separator: char) -> Vec<&str> {
	pieces(text, separator, true)
}

/// 式の並びを分ける。`1 << 2` の `<` は括弧ではない。
pub(super) fn split_values(text: &str, separator: char) -> Vec<&str> {
	pieces(text, separator, false)
}

/// 括弧の中を除いて分ける。`angles` なら `<` と `>` も括弧とみなす。
fn pieces(text: &str, separator: char, angles: bool) -> Vec<&str> {
	let mut parts = Vec::new();
	let mut depth = 0usize;
	let mut start = 0;
	let mut before = ' ';

	for (index, letter) in text.char_indices() {
		match letter {
			'<' | '>' if !angles => {}
			'<' | '(' | '[' | '{' => depth += 1,
			// `->` は括弧ではない。
			'>' if before == '-' => {}
			'>' | ')' | ']' | '}' => depth = depth.saturating_sub(1),
			_ if letter == separator && depth == 0 => {
				parts.push(text[start..index].trim());
				start = index + letter.len_utf8();
			}
			_ => {}
		}

		before = letter;
	}

	let last = text[start..].trim();

	if !last.is_empty() || !parts.is_empty() {
		parts.push(last);
	}

	parts
}

/// `Name<A, B>` を名前と引数に分ける。
fn generic(text: &str) -> Option<(&str, Vec<&str>)> {
	let inner = text.strip_suffix('>')?;
	let (name, inner) = inner.split_once('<')?;

	Some((name.trim(), split(inner, ',')))
}

/// 配列の型。`|` を含む要素は括弧で囲む。
fn array(item: &str) -> String {
	if item.contains(' ') {
		format!("({item})[]")
	} else {
		format!("{item}[]")
	}
}

/// 名前で引ける値の型。
fn record(item: &str) -> String {
	format!("Record<string, {item}>")
}

/// 値がないことのある型。
fn optional(item: &str) -> String {
	format!("{item} | null")
}

/// 渡せない型の説明。
fn refuse(text: &str) -> String {
	format!(
		"{text} cannot be exchanged with TS. Use numbers, strings, booleans, arrays or dictionaries"
	)
}

/// Swift の型。知らない型は Codable とみなし、TS では any にする。
pub(super) fn swift(text: &str, known: &[String]) -> Result<String, String> {
	let text = text.trim();

	if known.iter().any(|name| name == text) {
		return Ok(text.into());
	}

	if matches!(text, "Void" | "()") {
		return Ok("void".into());
	}

	if text.contains("->") || text.starts_with('(') || text.starts_with("inout ") {
		return Err(refuse(text));
	}

	if let Some(inner) = text.strip_suffix('?') {
		return Ok(optional(&swift(inner, known)?));
	}

	if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
		return Ok(match split(inner, ':').as_slice() {
			[key, value] if *key == "String" => record(&swift(value, known)?),
			[item] => array(&swift(item, known)?),
			_ => return Err(refuse(text)),
		});
	}

	Ok(match text {
		"String" | "Data" | "URL" | "UUID" => "string",
		"Int" | "Int8" | "Int16" | "Int32" | "Int64" | "UInt" | "UInt8" | "UInt16" | "UInt32"
		| "UInt64" | "Double" | "Float" | "CGFloat" | "Date" | "TimeInterval" => "number",
		"Bool" => "boolean",
		_ => "any",
	}
	.into())
}

/// Java と Kotlin の型。
pub(super) fn jvm(text: &str, known: &[String]) -> Result<String, String> {
	let text = text.trim();

	if known.iter().any(|name| name == text) {
		return Ok(text.into());
	}

	if text.contains("->") || text.ends_with("...") {
		return Err(refuse(text));
	}

	if let Some(inner) = text.strip_suffix('?') {
		return Ok(optional(&jvm(inner, known)?));
	}

	if text.replace(' ', "") == "byte[]" {
		return Ok("string".into());
	}

	if let Some(inner) = text.strip_suffix("[]") {
		return Ok(array(&jvm(inner, known)?));
	}

	if let Some((name, arguments)) = generic(text) {
		let name = name.rsplit('.').next().unwrap_or(name);

		return Ok(match (name, arguments.as_slice()) {
			(
				"List" | "ArrayList" | "MutableList" | "Collection" | "Set" | "MutableSet"
				| "Array" | "Iterable",
				[item],
			) => array(&jvm(item, known)?),
			("Map" | "HashMap" | "LinkedHashMap" | "MutableMap", [key, value])
				if *key == "String" =>
			{
				record(&jvm(value, known)?)
			}
			_ => return Err(refuse(text)),
		});
	}

	Ok(match text.rsplit('.').next().unwrap_or(text) {
		"void" | "Void" | "Unit" => "void",
		"String" | "CharSequence" | "char" | "Character" | "Char" | "ByteArray" => "string",
		"byte" | "short" | "int" | "long" | "float" | "double" | "Byte" | "Short" | "Integer"
		| "Int" | "Long" | "Float" | "Double" | "Number" => "number",
		"boolean" | "Boolean" => "boolean",
		"IntArray" | "LongArray" | "FloatArray" | "DoubleArray" => "number[]",
		"JSONObject" => "Record<string, any>",
		"JSONArray" => "any[]",
		"Object" | "Any" => "any",
		_ => return Err(refuse(text)),
	}
	.into())
}

/// C++ の型。`const` と参照は、値の受け渡しでは区別しない。
pub(super) fn cpp(text: &str, known: &[String]) -> Result<String, String> {
	let plain = text.replace('&', " ").replace("std::", "");
	let plain = plain
		.split_whitespace()
		.filter(|word| !matches!(*word, "const" | "inline"))
		.collect::<Vec<_>>()
		.join(" ");

	if known.contains(&plain) {
		return Ok(plain);
	}

	if plain.contains('*') {
		return Err(refuse(text));
	}

	if let Some((name, arguments)) = generic(&plain) {
		return Ok(match (name, arguments.as_slice()) {
			("vector", [item]) => array(&cpp(item, known)?),
			("optional", [item]) => optional(&cpp(item, known)?),
			("map" | "unordered_map", [key, value]) if *key == "string" => {
				record(&cpp(value, known)?)
			}
			_ => return Err(refuse(text)),
		});
	}

	Ok(match plain.as_str() {
		"void" => "void",
		"bool" => "boolean",
		"string" => "string",
		"ruvo::Json" => "any",
		"short" | "int" | "long" | "long long" | "unsigned" | "unsigned int" | "unsigned long"
		| "unsigned long long" | "float" | "double" | "size_t" | "int8_t" | "int16_t"
		| "int32_t" | "int64_t" | "uint8_t" | "uint16_t" | "uint32_t" | "uint64_t" => "number",
		_ => return Err(refuse(text)),
	}
	.into())
}

/// 引数に書いた、値を返さないコールバックの型。コールバックでなければ None。
///
/// Swift は `(T) -> Void`、Kotlin は `(T) -> Unit`、Java は `Runnable` と `Consumer<T>`、
/// C++ は `std::function<void(T)>`。渡せる値は一つまで。
pub(super) fn callback(
	language: NativeLanguage,
	text: &str,
	known: &[String],
) -> Option<Result<String, String>> {
	let text = text.trim();
	let inner = match language {
		NativeLanguage::Swift => {
			// `@escaping` などの属性は読み飛ばす。省略できるコールバックは対象外。
			let mut rest = text;

			while rest.starts_with('@') {
				rest = rest
					.split_once(char::is_whitespace)
					.map_or("", |(_, tail)| tail)
					.trim_start();
			}

			let (input, output) = rest.split_once("->")?;

			if !matches!(output.trim(), "Void" | "()") {
				return None;
			}

			input.trim().strip_prefix('(')?.strip_suffix(')')?
		}
		NativeLanguage::Kotlin => {
			let (input, output) = text.split_once("->")?;

			if output.trim() != "Unit" {
				return None;
			}

			input.trim().strip_prefix('(')?.strip_suffix(')')?
		}
		NativeLanguage::Java => {
			let plain = text.strip_prefix("java.util.function.").unwrap_or(text);

			if plain == "Runnable" {
				""
			} else {
				plain.strip_prefix("Consumer<")?.strip_suffix('>')?
			}
		}
		NativeLanguage::Cpp => {
			let start = text.find("function<")? + "function<".len();
			let inner = text[start..]
				.trim_start()
				.strip_prefix("void")?
				.trim_start();
			let end = inner.rfind('>')?;

			inner[..end].trim().strip_prefix('(')?.strip_suffix(')')?
		}
	};
	let values: Vec<&str> = split(inner, ',')
		.into_iter()
		.filter(|value| !value.is_empty() && *value != "void")
		.collect();
	let value = match values.as_slice() {
		[] => return Some(Ok("() => void".into())),
		[value] => *value,
		_ => {
			return Some(Err(format!(
				"The callback of {text} can receive only one value. Group them in a struct"
			)));
		}
	};
	let ts = match language {
		NativeLanguage::Swift => swift(value, known),
		NativeLanguage::Cpp => cpp(value, known),
		_ => jvm(value, known),
	};

	Some(ts.map(|ts| format!("(value: {ts}) => void")))
}
