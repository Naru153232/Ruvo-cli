//! 宣言を探す前に、注釈と条件コンパイルの書き方をそろえる。
//!
//! 主な機能
//! - Java と Kotlin の `@Name(...)`、C++ の `[[...]]` を空白にする
//! - `#if` で分かれた枝の条件を、位置から引けるようにする
//! - Kotlin の `@file:JvmName` を読む

use super::NativeLanguage;
use super::parse::{balanced, is_word, mask};

/// ある位置から次の `#if` などの行までの、選ばれる条件。
struct State {
	start: usize,
	condition: Option<String>,
	/// 囲む `#if` の番号と枝の番号。
	branches: Vec<(usize, usize)>,
}

/// `#if` から `#endif` までの、読んでいる途中の一組。
struct Level {
	group: usize,
	branch: usize,
	/// 先に書かれた枝の条件。
	previous: Vec<String>,
	/// 今の枝の条件。`#else` では None。
	current: Option<String>,
}

/// 条件コンパイルの枝の一覧。
pub(super) struct Conditions(Vec<State>);

impl Conditions {
	/// 注釈と文字列を除いた `text` から、枝を読む。
	pub(super) fn read(text: &str) -> Self {
		let mut states = Vec::new();
		let mut levels: Vec<Level> = Vec::new();
		let mut groups = 0;
		let mut start = 0;

		for line in text.split_inclusive('\n') {
			start += line.len();

			let Some(rest) = line.trim().strip_prefix('#') else {
				continue;
			};
			let rest = rest.trim_start();
			let end = rest
				.find(|letter: char| !letter.is_ascii_alphabetic())
				.unwrap_or(rest.len());
			let (word, value) = (&rest[..end], rest[end..].trim());

			match word {
				"if" | "ifdef" | "ifndef" => {
					let condition = match word {
						"ifdef" => format!("defined({value})"),
						"ifndef" => format!("!defined({value})"),
						_ => value.to_owned(),
					};

					levels.push(Level {
						group: groups,
						branch: 0,
						previous: Vec::new(),
						current: Some(condition),
					});
					groups += 1;
				}
				"elseif" | "elif" | "else" => {
					if let Some(level) = levels.last_mut() {
						level.previous.extend(level.current.take());
						level.branch += 1;
						level.current = (word != "else").then(|| value.to_owned());
					}
				}
				"endif" => {
					levels.pop();
				}
				_ => continue,
			}

			states.push(State::new(start, &levels));
		}

		Self(states)
	}

	/// `offset` の条件と、囲む枝。
	pub(super) fn at(&self, offset: usize) -> (Option<String>, Vec<(usize, usize)>) {
		self.0
			.iter()
			.rev()
			.find(|state| state.start <= offset)
			.map(|state| (state.condition.clone(), state.branches.clone()))
			.unwrap_or_default()
	}
}

impl State {
	/// 外側から順に、すべての条件をつなぐ。
	fn new(start: usize, levels: &[Level]) -> Self {
		let parts: Vec<String> = levels
			.iter()
			.flat_map(|level| {
				let previous = level.previous.iter().map(|text| format!("!({text})"));

				previous.chain(level.current.iter().map(|text| format!("({text})")))
			})
			.collect();

		Self {
			start,
			condition: (!parts.is_empty()).then(|| parts.join(" && ")),
			branches: levels
				.iter()
				.map(|level| (level.group, level.branch))
				.collect(),
		}
	}
}

/// 注釈、文字列、属性を、長さと改行を保ったまま空白にする。
///
/// Swift の属性は、`@escaping` のように型の一部になるので残す。
pub(super) fn clean(language: NativeLanguage, source: &str) -> String {
	let text = mask(language, source);
	let ranges = match language {
		NativeLanguage::Swift => return text,
		NativeLanguage::Cpp => attributes(&text),
		NativeLanguage::Java | NativeLanguage::Kotlin => annotations(&text, language),
	};
	let mut result = String::with_capacity(text.len());
	let mut place = 0;

	for (start, end) in ranges {
		result.push_str(&text[place..start]);
		result.extend(text[start..end].bytes().map(|byte| match byte {
			b'\n' => '\n',
			_ => ' ',
		}));
		place = end;
	}

	result.push_str(&text[place..]);
	result
}

/// C++ の `[[...]]` の範囲。
fn attributes(text: &str) -> Vec<(usize, usize)> {
	let mut found = Vec::new();
	let mut place = 0;

	while let Some(start) = text[place..].find("[[").map(|index| place + index) {
		let Some(length) = text[start..].find("]]") else {
			break;
		};

		place = start + length + 2;
		found.push((start, place));
	}

	found
}

/// Java と Kotlin の `@Name` と `@Name(...)` の範囲。
fn annotations(text: &str, language: NativeLanguage) -> Vec<(usize, usize)> {
	let bytes = text.as_bytes();
	let mut found = Vec::new();
	let mut place = 0;

	while let Some(start) = text[place..].find('@').map(|index| place + index) {
		let length = bytes[start + 1..]
			.iter()
			// `@file:JvmName` のような付ける先も、名前に含める。
			.position(|byte| !(is_word(*byte) || matches!(byte, b'.' | b':')))
			.unwrap_or(text.len() - start - 1);
		let mut end = start + 1 + length;
		let name = &text[start + 1..end];

		place = end;

		// Kotlin の `return@name` と `name@` は、行き先の名前である。
		let label = start > 0 && is_word(bytes[start - 1]);

		if name.is_empty() || name == "interface" || label {
			continue;
		}

		// Kotlin では、空白の後の括弧は関数の型の引数である。
		let rest = &text[end..];
		let gap = match language {
			NativeLanguage::Java => rest.len() - rest.trim_start().len(),
			_ => 0,
		};

		if rest[gap..].starts_with('(') {
			end += gap + balanced(&bytes[end + gap..], b'(', b')');
		}

		place = end;
		found.push((start, end));
	}

	found
}

/// Kotlin の `@file:JvmName("名前")` の名前。
pub(super) fn file_class(source: &str) -> Option<String> {
	const MARK: &str = "@file:JvmName(";
	// 注釈の中に書かれたものは読まない。文字列の中身は元のソースから取り出す。
	let start = mask(NativeLanguage::Kotlin, source).find(MARK)? + MARK.len();
	let name = source.get(start..)?.split(')').next()?.split('"').nth(1)?;

	super::parse::is_identifier(name).then(|| name.to_owned())
}
