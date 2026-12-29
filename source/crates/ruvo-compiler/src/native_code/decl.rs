//! 同じファイルに書いた構造体と列挙型を読み、TS の型にする。
//!
//! 対象は、Swift の `struct` と `enum X: String`、Kotlin の `data class` と `enum class`、
//! Java の `record` と `enum`、C++ の `struct` と `enum class`。読めない形は対象にせず、
//! 使った場所が今までどおりの型になる。

use std::ops::Range;

use super::NativeLanguage;
use super::clean::clean;
use super::parse::{balanced, is_identifier, is_word};
use super::types;

/// 構造体の項目一つ。
#[derive(Clone, Debug)]
pub struct NativeField {
	pub name: String,
	/// TS の型。
	pub ts: String,
}

/// TS に型として見せる宣言。
#[derive(Clone, Debug)]
pub enum NativeShape {
	/// 項目を持つ構造体。
	Record(Vec<NativeField>),
	/// 受け渡す文字列を並べた列挙型。
	Choice(Vec<String>),
}

/// 型の名前と中身。
#[derive(Clone, Debug)]
pub struct NativeType {
	pub name: String,
	pub shape: NativeShape,
}

/// 宣言の見つかった場所。
struct Found {
	name: String,
	/// 構造体か。偽なら列挙型。
	record: bool,
	/// 中身の範囲。丸括弧か波括弧の内側。
	body: Range<usize>,
}

impl NativeType {
	/// TS の宣言。
	pub(super) fn declaration(&self) -> String {
		match &self.shape {
			NativeShape::Record(fields) => {
				let lines: String = fields
					.iter()
					.map(|field| {
						// 値がなくてよい項目は、書かなくてもよい。
						let mark = if field.ts.ends_with("| null") {
							"?"
						} else {
							""
						};

						// CodingKeys の名前は、`-` などを含むことがある。
						let name = if is_identifier(&field.name) {
							field.name.clone()
						} else {
							format!("\"{}\"", field.name)
						};

						format!("\t{name}{mark}: {};\n", field.ts)
					})
					.collect();

				format!("export interface {} {{\n{lines}}}\n", self.name)
			}
			NativeShape::Choice(names) => {
				let list: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();

				format!("export type {} = {};\n", self.name, list.join(" | "))
			}
		}
	}
}

/// `text` の一部の、始まりの位置。
fn offset_in(text: &str, part: &str) -> usize {
	part.as_ptr() as usize - text.as_ptr() as usize
}

/// 宣言の名前の後の、`open` の位置。Kotlin の列挙型は、間に引数を書ける。
fn opening(rest: &str, open: u8, skip: bool) -> Option<(usize, String)> {
	let mut between = String::new();
	let mut place = 0;

	while place < rest.len() {
		let start = place + rest[place..].find([open as char, '('])?;

		between.push_str(&rest[place..start]);

		if rest.as_bytes()[start] == open {
			return Some((start, between));
		}

		if !skip {
			return None;
		}

		place = start + balanced(&rest.as_bytes()[start..], b'(', b')');
	}

	None
}

/// `keyword` の後の名前と、`open` から始まる括弧の中を読む。
fn find(text: &str, keyword: &str, open: u8, record: bool, found: &mut Vec<Found>) {
	let close = if open == b'(' { b')' } else { b'}' };

	for (offset, _) in text.match_indices(keyword) {
		if offset > 0 && is_word(text.as_bytes()[offset - 1]) {
			continue;
		}

		let after = &text[offset + keyword.len()..];
		let after = after.trim_start();
		let end = after
			.find(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
			.unwrap_or(after.len());
		let (name, rest) = after.split_at(end);

		// `enum class` を、Java の `enum` として読まない。
		if !is_identifier(name) || name == "class" || name == "struct" {
			continue;
		}

		let Some((start, between)) = opening(rest, open, keyword == "enum class ") else {
			continue;
		};

		// 型引数のある型と、宣言でない場所は読まない。
		if between.contains(['<', ';', '=', '}', ')']) {
			continue;
		}

		let length = balanced(&rest.as_bytes()[start..], open, close);

		if length < 2 {
			continue;
		}

		let first = offset_in(text, rest) + start;

		found.push(Found {
			name: name.to_owned(),
			record,
			body: first + 1..first + length - 1,
		});
	}
}

/// 波括弧の中を除いた、行と `;` ごとの文。中身のあった所には `{}` を残す。
fn statements(language: NativeLanguage, body: &str) -> Vec<String> {
	let cpp = language == NativeLanguage::Cpp;
	let mut found = Vec::new();
	let mut last = String::new();
	let mut depth = 0usize;
	let mut parens = 0usize;

	for letter in body.chars() {
		if depth > 0 {
			match letter {
				'{' => depth += 1,
				'}' => depth -= 1,
				_ => {}
			}

			if depth == 0 {
				last.push('}');

				// C++ の関数の本体の後には、`;` も改行もなく次の宣言を書ける。
				if cpp && parens == 0 && last.contains('(') && !last.contains('=') {
					found.push(std::mem::take(&mut last));
				}
			}

			continue;
		}

		match letter {
			'{' => depth = 1,
			'(' => parens += 1,
			')' => parens = parens.saturating_sub(1),
			_ => {}
		}

		let done = match letter {
			';' => true,
			'\n' if parens > 0 => false,
			// C++ の宣言は、`;` まで何行でも続く。
			'\n' if cpp => {
				let text = last.trim();

				text.starts_with('#') || text.ends_with([':', '}'])
			}
			'\n' => true,
			_ => false,
		};

		if done {
			found.push(std::mem::take(&mut last));
		} else {
			last.push(letter);
		}
	}

	found.push(last);
	found
}

/// 修飾子を除く。
fn strip<'a>(mut text: &'a str, words: &[&str]) -> &'a str {
	loop {
		text = text.trim_start();

		let Some(rest) = words.iter().find_map(|word| {
			text.strip_prefix(word)
				.filter(|rest| rest.starts_with(char::is_whitespace))
		}) else {
			return text;
		};

		text = rest;
	}
}

/// `= 既定値` を除く。
fn without_default(text: &str) -> &str {
	types::split(text, '=')
		.first()
		.copied()
		.unwrap_or_default()
		.trim()
}

/// Swift の `let` と `var` の後を、項目ごとの名前と型にする。
fn swift_fields(rest: &str) -> Option<Vec<(&str, &str)>> {
	let mut rest = rest;

	if let Some(open) = rest.find('{') {
		rest = &rest[..open];

		// 既定値の後の波括弧は変化の監視で、それ以外は値を計算するだけの項目。
		if !rest.contains('=') {
			return Some(Vec::new());
		}
	}

	let mut found = Vec::new();
	let mut shared = None;

	// `x, y: Double` の型は、後ろに書いたものを共有する。
	for part in types::split(rest, ',').into_iter().rev() {
		if let Some((name, kind)) = part.split_once(':') {
			shared = Some(without_default(kind));
			found.push((name, shared?));
		} else if let Some((name, value)) = part.split_once('=') {
			shared = None;
			found.push((name, literal(value.trim())));
		} else {
			found.push((part, shared?));
		}
	}

	found.reverse();
	Some(found)
}

/// 型を書いていない項目の、既定値から分かる型。文字列の中身は空白になっている。
fn literal(value: &str) -> &'static str {
	match value {
		"" => "String",
		"true" | "false" => "Bool",
		_ if value.parse::<f64>().is_ok() => "Double",
		_ => "Any",
	}
}

/// C++ の文を、項目ごとの名前と型にする。関数と型の宣言は空になる。
fn cpp_fields(item: &str) -> Option<Vec<(&str, &str)>> {
	const OTHERS: &[&str] = &[
		"static", "using", "typedef", "friend", "template", "operator", "struct", "class", "enum",
		"union",
	];
	let item = ["public:", "private:", "protected:"]
		.iter()
		.find_map(|label| item.strip_prefix(label))
		.unwrap_or(item)
		.trim();
	let mut parts = types::split(item, ',').into_iter().map(|part| {
		// `= 既定値` と `{既定値}` を除く。
		part.split(['=', '{']).next().unwrap_or_default().trim()
	});
	let first = parts.next().unwrap_or_default();
	let other = first
		.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
		.any(|word| OTHERS.contains(&word));

	if first.is_empty() || first.contains('(') || first.ends_with(':') || item.starts_with('#') {
		return Some(Vec::new());
	}

	if other {
		return Some(Vec::new());
	}

	let (kind, name) = first.rsplit_once(char::is_whitespace)?;
	let mut found = vec![(name, kind)];

	found.extend(parts.map(|name| (name, kind)));
	Some(found)
}

/// 項目の名前と、ソースに書かれた型を並べる。一つでも読めなければ None。
fn fields(language: NativeLanguage, body: &str) -> Option<Vec<(String, String)>> {
	const MODIFIERS: &[&str] = &["public", "internal", "final", "override", "mutable"];
	let items: Vec<String> = match language {
		NativeLanguage::Swift | NativeLanguage::Cpp => statements(language, body),
		_ => types::split(body, ',')
			.into_iter()
			.map(str::to_owned)
			.collect(),
	};
	let mut found = Vec::new();

	for item in &items {
		let item = strip(item.trim(), MODIFIERS);

		if item.is_empty() {
			continue;
		}

		let members = match language {
			NativeLanguage::Swift => {
				let Some(rest) = item
					.strip_prefix("let ")
					.or_else(|| item.strip_prefix("var "))
				else {
					continue;
				};

				swift_fields(rest)?
			}
			NativeLanguage::Kotlin => {
				let rest = item
					.strip_prefix("val ")
					.or_else(|| item.strip_prefix("var "))?;
				let (name, kind) = rest.split_once(':')?;

				vec![(name, without_default(kind))]
			}
			NativeLanguage::Java => {
				let (kind, name) = item.rsplit_once(char::is_whitespace)?;

				vec![(name, kind)]
			}
			NativeLanguage::Cpp => cpp_fields(item)?,
		};

		for (name, kind) in members {
			let name = name.trim().trim_matches('`');

			if !is_identifier(name) {
				return None;
			}

			found.push((name.to_owned(), kind.trim().to_owned()));
		}
	}

	(!found.is_empty()).then_some(found)
}

/// 列挙型の名前を並べる。値の引数と本体は読み飛ばす。
fn choices(body: &str) -> Option<Vec<String>> {
	let mut found = Vec::new();
	// Java と Kotlin は、`;` の後に関数などを書ける。
	let head = types::split_values(body, ';')
		.first()
		.copied()
		.unwrap_or_default();

	for item in types::split_values(head, ',') {
		let name = item.split(['=', '(', '{']).next().unwrap_or_default();
		let name = name.trim().trim_matches('`');

		if name.is_empty() {
			continue;
		}

		if !is_identifier(name) {
			return None;
		}

		found.push(name.to_owned());
	}

	(!found.is_empty()).then_some(found)
}

/// Swift の `case` の名前と、受け渡しに使う生の値。値は文字列の中なので `source` から読む。
fn swift_cases(text: &str, source: &str, body: &Range<usize>) -> Option<Vec<(String, String)>> {
	const WORD: &[u8] = b"case";
	let inner = &text[body.clone()];
	let bytes = inner.as_bytes();
	let mut found = Vec::new();
	let mut depth = 0usize;
	let mut place = 0;

	while place < bytes.len() {
		match bytes[place] {
			b'{' => depth += 1,
			b'}' => depth = depth.saturating_sub(1),
			_ => {}
		}

		let after = place + WORD.len();
		let is_case = depth == 0
			&& bytes[place..].starts_with(WORD)
			&& (place == 0 || !is_word(bytes[place - 1]))
			&& bytes.get(after).is_some_and(u8::is_ascii_whitespace);

		if !is_case {
			place += 1;
			continue;
		}

		// 行の終わりの `,` は、次の行に続く。
		let end = (after..bytes.len())
			.find(|index| match bytes[*index] {
				b';' => true,
				b'\n' => {
					let line = inner[after..*index].trim();

					!line.is_empty() && !line.ends_with(',')
				}
				_ => false,
			})
			.unwrap_or(bytes.len());

		for item in types::split(&inner[after..end], ',') {
			let (name, value) = match item.split_once('=') {
				Some((name, value)) => (name, Some(value)),
				None => (item, None),
			};
			let name = name.trim().trim_matches('`');

			if !is_identifier(name) {
				return None;
			}

			// 空白にした値は末尾が削られているので、始まりの位置だけを使う。
			let value = match value {
				Some(_) => quoted(source.get(offset_in(text, item) + item.find('=')? + 1..)?)?,
				None => name,
			};

			found.push((name.to_owned(), value.to_owned()));
		}

		place = end;
	}

	(!found.is_empty()).then_some(found)
}

/// 先頭の、エスケープのない文字列の中身。
fn quoted(text: &str) -> Option<&str> {
	let inner = text.trim_start().strip_prefix('"')?;
	let value = &inner[..inner.find('"')?];

	// `"""` は空の文字列ではない。
	let plain = !value.contains(['\\', '\n']) && !inner.starts_with("\"\"");

	plain.then_some(value)
}

/// 構造体の直下にある `enum CodingKeys` の範囲。
fn coding_keys(text: &str, body: &Range<usize>) -> Option<Range<usize>> {
	let inner = &text[body.clone()];

	inner
		.match_indices("enum CodingKeys")
		.find_map(|(offset, _)| {
			let before = &inner[..offset];

			// 中の構造体のものは使わない。
			if before.matches('{').count() != before.matches('}').count() {
				return None;
			}

			let open = offset + inner[offset..].find('{')?;
			let length = balanced(&inner.as_bytes()[open..], b'{', b'}');

			Some(body.start + open + 1..body.start + open + length - 1)
		})
}

/// CodingKeys に合わせて項目の名前を変え、書かれていない項目を除く。
fn rename(
	fields: Vec<(String, String)>,
	text: &str,
	source: &str,
	body: &Range<usize>,
) -> Option<Vec<(String, String)>> {
	let Some(range) = coding_keys(text, body) else {
		return Some(fields);
	};
	let keys = swift_cases(text, source, &range)?;

	Some(
		fields
			.into_iter()
			.filter_map(|(name, kind)| {
				let (_, value) = keys.iter().find(|(key, _)| *key == name)?;

				Some((value.clone(), kind))
			})
			.collect(),
	)
}

/// 名前が文字列になる Swift の列挙型か。ほかの列挙型は、JSON の形が名前と違う。
fn is_text_enum(text: &str, name: &str) -> bool {
	text.match_indices("enum ").any(|(offset, _)| {
		let rest = text[offset + 5..].trim_start();

		rest.strip_prefix(name).is_some_and(|rest| {
			let head = rest.split('{').next().unwrap_or_default();

			head.trim_start().starts_with(':') && head.contains("String")
		})
	})
}

/// ファイルの中の宣言をすべて読む。
pub(super) fn read(language: NativeLanguage, source: &str) -> Vec<NativeType> {
	let text = clean(language, source);
	let mut found = Vec::new();

	match language {
		NativeLanguage::Swift => {
			find(&text, "struct ", b'{', true, &mut found);
			find(&text, "enum ", b'{', false, &mut found);
			found.retain(|item| {
				item.record || (item.name != "CodingKeys" && is_text_enum(&text, &item.name))
			});
		}
		NativeLanguage::Kotlin => {
			find(&text, "data class ", b'(', true, &mut found);
			find(&text, "enum class ", b'{', false, &mut found);
		}
		NativeLanguage::Java => {
			find(&text, "record ", b'(', true, &mut found);
			find(&text, "enum ", b'{', false, &mut found);
		}
		NativeLanguage::Cpp => {
			find(&text, "struct ", b'{', true, &mut found);
			find(&text, "enum class ", b'{', false, &mut found);
		}
	}

	resolve(language, &text, source, found)
}

/// 見つけた宣言の中身を読み、TS の型にする。読めない型を使う宣言も、読めないものとして扱う。
fn resolve(
	language: NativeLanguage,
	text: &str,
	source: &str,
	found: Vec<Found>,
) -> Vec<NativeType> {
	let mut known: Vec<String> = found.iter().map(|item| item.name.clone()).collect();

	// 一つ除くと、それを使う型も読めなくなることがある。減らなくなるまで繰り返す。
	loop {
		let types: Vec<NativeType> = found
			.iter()
			.filter_map(|item| {
				Some(NativeType {
					name: item.name.clone(),
					shape: shape(language, text, source, item, &known)?,
				})
			})
			.collect();
		let names: Vec<String> = types.iter().map(|item| item.name.clone()).collect();

		if names == known {
			return types;
		}

		known = names;
	}
}

/// 宣言一つの中身。読めなければ None。
fn shape(
	language: NativeLanguage,
	text: &str,
	source: &str,
	item: &Found,
	known: &[String],
) -> Option<NativeShape> {
	let body = &text[item.body.clone()];

	if !item.record {
		return Some(NativeShape::Choice(match language {
			NativeLanguage::Swift => swift_cases(text, source, &item.body)?
				.into_iter()
				.map(|(_, value)| value)
				.collect(),
			_ => choices(body)?,
		}));
	}

	let mut members = fields(language, body)?;

	if language == NativeLanguage::Swift {
		members = rename(members, text, source, &item.body)?;
	}

	members
		.into_iter()
		.map(|(name, kind)| {
			let ts = match language {
				NativeLanguage::Swift => types::swift(&kind, known),
				NativeLanguage::Cpp => types::cpp(&kind, known),
				_ => types::jvm(&kind, known),
			};

			ts.ok().map(|ts| NativeField { name, ts })
		})
		.collect::<Option<Vec<_>>>()
		.map(NativeShape::Record)
}
