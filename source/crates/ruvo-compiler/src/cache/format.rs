//! 保存ファイルの形式。先頭の 3 行で形式、コンパイラの版、本体の検査値を示し、
//! 本体は「バイト数、改行、内容、改行」の並びにして、エスケープなしで読み書きする。

use crate::barrel::Unsplit;
use crate::script::{Import, Script};
use crate::ui::Analysis;
use crate::{UiCounts, WidgetDefinition};

const MAGIC: &str = "ruvo-compiler-cache 6";

/// 変換結果を決める入力。保存した値と完全に一致したときだけ再利用する。
pub(super) struct Input<'a> {
	pub version: &'a str,
	pub id: &'a str,
	pub entry: bool,
	pub source: &'a str,
}

/// 8 バイトずつ混ぜる検査値。途中で切れた書き込みや内容の破損を検出する。
/// 掛ける数が奇数なので、1 つの区切りだけが変わった場合は必ず値が変わる。
pub(super) fn checksum(bytes: &[u8]) -> u64 {
	let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ bytes.len() as u64;
	let (words, rest) = bytes.as_chunks::<8>();

	for word in words {
		hash = (hash ^ u64::from_le_bytes(*word))
			.wrapping_mul(0x0000_0100_0000_01b3)
			.rotate_left(29);
	}

	for byte in rest {
		hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
	}

	hash
}

/// 長さを付けて 1 項目を書く。
fn field(out: &mut Vec<u8>, value: &str) {
	out.extend_from_slice(value.len().to_string().as_bytes());
	out.push(b'\n');
	out.extend_from_slice(value.as_bytes());
	out.push(b'\n');
}

/// 入力と変換結果を 1 つのファイルの内容にする。
pub(super) fn encode(input: &Input<'_>, script: &Script) -> Vec<u8> {
	let size = input.source.len() + script.code.len() + script.map.as_ref().map_or(0, String::len);
	let mut body = Vec::with_capacity(size + 256);

	field(&mut body, input.id);
	field(&mut body, if input.entry { "1" } else { "0" });
	field(&mut body, input.source);
	field(&mut body, &script.code);
	field(&mut body, if script.map.is_some() { "1" } else { "0" });
	field(&mut body, script.map.as_deref().unwrap_or_default());
	let ui = script.ui.as_ref().map_or(String::new(), |analysis| {
		let ui = analysis.counts;

		format!(
			"{},{},{}",
			ui.static_elements, ui.dynamic_elements, ui.static_leaves
		)
	});

	field(&mut body, &ui);

	if let Some(analysis) = &script.ui {
		let components = if analysis.components.is_empty() {
			String::new()
		} else {
			serde_json::to_string(&analysis.components).expect("component names and positions")
		};

		field(&mut body, &components);
	}
	field(&mut body, &script.imports.len().to_string());

	for import in &script.imports {
		field(&mut body, &import.specifier);
		field(&mut body, &import.id);
		field(&mut body, if import.exported.is_some() { "1" } else { "0" });

		if let Some(name) = &import.exported {
			field(&mut body, name);
		}
	}

	field(&mut body, &script.unsplit.len().to_string());

	for group in &script.unsplit {
		field(&mut body, &group.id);
		field(&mut body, if group.namespace { "1" } else { "0" });
		field(&mut body, &group.names.len().to_string());

		for name in &group.names {
			field(&mut body, name);
		}
	}

	field(&mut body, &script.widgets.len().to_string());

	for widget in &script.widgets {
		field(&mut body, &widget.name);
		field(&mut body, &widget.title);
		field(&mut body, widget.size.as_deref().unwrap_or_default());
		field(&mut body, if widget.kind.is_some() { "1" } else { "0" });
		if let Some(kind) = &widget.kind {
			field(&mut body, kind);
		}
	}

	let head = format!("{MAGIC}\n{}\n{:016x}\n", input.version, checksum(&body));
	let mut out = Vec::with_capacity(head.len() + body.len());

	out.extend_from_slice(head.as_bytes());
	out.append(&mut body);
	out
}

/// 読み込んだ内容を先頭から順に取り出す。
struct Reader<'a> {
	rest: &'a [u8],
}

impl<'a> Reader<'a> {
	/// 改行までの 1 行を取り出す。
	fn line(&mut self) -> Option<&'a str> {
		let end = self.rest.iter().position(|byte| *byte == b'\n')?;
		let (line, rest) = self.rest.split_at(end);

		self.rest = &rest[1..];
		std::str::from_utf8(line).ok()
	}

	/// 長さを読んで 1 項目を取り出す。長さが残りを超えていれば破損とみなす。
	fn field(&mut self) -> Option<&'a str> {
		let length: usize = self.line()?.parse().ok()?;

		if length >= self.rest.len() || self.rest[length] != b'\n' {
			return None;
		}

		let (value, rest) = self.rest.split_at(length);

		self.rest = &rest[1..];
		std::str::from_utf8(value).ok()
	}

	/// 分割しなかった公開名の記録。件数が残りのバイト数に収まることを確かめる。
	fn unsplit(&mut self) -> Option<Vec<Unsplit>> {
		let count: usize = self.field()?.parse().ok()?;

		if count > self.rest.len() / 11 {
			return None;
		}

		let mut groups = Vec::with_capacity(count);

		for _ in 0..count {
			let id = self.field()?.to_string();
			let namespace = self.flag()?;
			let count: usize = self.field()?.parse().ok()?;

			if count == 0 || count > self.rest.len() / 3 {
				return None;
			}

			let mut names = Vec::with_capacity(count);

			for _ in 0..count {
				names.push(self.field()?.to_string());
			}

			groups.push(Unsplit {
				id,
				names,
				namespace,
			});
		}

		Some(groups)
	}

	/// "1" か "0" の項目を読む。
	fn flag(&mut self) -> Option<bool> {
		match self.field()? {
			"1" => Some(true),
			"0" => Some(false),
			_ => None,
		}
	}
}

/// JSX の集計を読む。空なら集計なし。
fn ui(text: &str) -> Option<Option<UiCounts>> {
	if text.is_empty() {
		return Some(None);
	}

	let mut numbers = text.split(',').map(|n| n.parse::<usize>().ok());
	let counts = UiCounts {
		static_elements: numbers.next()??,
		dynamic_elements: numbers.next()??,
		static_leaves: numbers.next()??,
	};

	numbers.next().is_none().then_some(Some(counts))
}

/// 保存内容が `input` の変換結果ならそれを返す。版や入力の違い、破損では None。
pub(super) fn decode(bytes: &[u8], input: &Input<'_>) -> Option<Script> {
	let mut reader = Reader { rest: bytes };

	if reader.line()? != MAGIC || reader.line()? != input.version {
		return None;
	}

	let expected = u64::from_str_radix(reader.line()?, 16).ok()?;

	if checksum(reader.rest) != expected {
		return None;
	}

	if reader.field()? != input.id
		|| reader.flag()? != input.entry
		|| reader.field()? != input.source
	{
		return None;
	}

	let code = reader.field()?.to_string();
	let has_map = reader.flag()?;
	let map = reader.field()?;
	let ui = match ui(reader.field()?)? {
		Some(counts) => {
			let components = match reader.field()? {
				"" => Vec::new(),
				text => serde_json::from_str(text).ok()?,
			};

			Some(Analysis { counts, components })
		}
		None => None,
	};
	let count: usize = reader.field()?.parse().ok()?;

	// 指定子、解決先、公開名の有無で 1 件は 10 バイト以上。件数が壊れていれば確保せずに外す。
	if count > reader.rest.len() / 10 {
		return None;
	}

	let mut imports = Vec::with_capacity(count);

	for _ in 0..count {
		imports.push(Import {
			specifier: reader.field()?.to_string(),
			id: reader.field()?.to_string(),
			exported: if reader.flag()? {
				Some(reader.field()?.into())
			} else {
				None
			},
		});
	}

	let unsplit = reader.unsplit()?;
	let count: usize = reader.field()?.parse().ok()?;

	// 1 件は 4 項目で 13 バイト以上になる。
	if count > reader.rest.len() / 13 {
		return None;
	}

	let mut widgets = Vec::with_capacity(count);

	for _ in 0..count {
		let name = reader.field()?.to_string();
		let title = reader.field()?.to_string();
		let size = reader.field()?;

		widgets.push(WidgetDefinition {
			name,
			title,
			size: (!size.is_empty()).then(|| size.to_string()),
			kind: if reader.flag()? {
				Some(reader.field()?.to_string())
			} else {
				None
			},
		});
	}

	reader.rest.is_empty().then(|| Script {
		uses_public_env: false,
		ui,
		widgets,
		unsplit,
		code,
		map: has_map.then(|| map.to_string()),
		imports,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	const INPUT: Input<'static> = Input {
		version: "v",
		id: "src/a.ts",
		entry: false,
		source: "export const a = 1;\n",
	};

	/// 正しい内容の本体と、その前に付く 3 行を分けて返す。
	fn parts() -> (String, Vec<u8>) {
		let script = Script {
			uses_public_env: false,
			ui: Some(Analysis {
				counts: UiCounts {
					static_elements: 1,
					dynamic_elements: 2,
					static_leaves: 3,
				},
				components: vec![crate::ComponentUse {
					component: crate::Component::Tabs,
					line: 3,
					column: 9,
				}],
			}),
			code: "const a = 1;\n".to_string(),
			map: Some("{}".to_string()),
			imports: vec![Import {
				specifier: "./b".to_string(),
				id: "src/b.ts".to_string(),
				exported: None,
			}],
			unsplit: vec![Unsplit {
				id: "node_modules/items/index.js".to_string(),
				namespace: true,
				names: vec!["add".to_owned(), "all".to_owned()],
			}],
			widgets: vec![WidgetDefinition {
				name: "today".to_string(),
				kind: None,
				title: "今日".to_string(),
				size: None,
			}],
		};
		let bytes = encode(&INPUT, &script);
		let head = bytes.iter().position(|byte| *byte == b'\n').unwrap() + 1;
		let body = bytes
			.iter()
			.skip(head)
			.position(|byte| *byte == b'\n')
			.unwrap()
			+ head
			+ 18;

		(
			String::from_utf8(bytes[..head].to_vec()).unwrap(),
			bytes[body..].to_vec(),
		)
	}

	/// 本体に合う検査値を付け直す。検査値では見つからない破損を作るために使う。
	fn sealed(body: &[u8]) -> Vec<u8> {
		let mut bytes = format!("{MAGIC}\nv\n{:016x}\n", checksum(body)).into_bytes();

		bytes.extend_from_slice(body);
		bytes
	}

	/// 書いた内容をそのまま読み戻す。
	#[test]
	fn round_trip_keeps_every_field() {
		let (head, body) = parts();
		let script = decode(&sealed(&body), &INPUT).unwrap();

		assert_eq!(head, format!("{MAGIC}\n"));
		assert_eq!(script.code, "const a = 1;\n");
		assert_eq!(script.map.as_deref(), Some("{}"));
		let ui = script.ui.unwrap();

		assert_eq!(ui.counts.static_leaves, 3);
		assert_eq!(ui.components[0].component, crate::Component::Tabs);
		assert_eq!((ui.components[0].line, ui.components[0].column), (3, 9));
		assert_eq!(script.imports.len(), 1);
		assert_eq!(script.imports[0].specifier, "./b");
		assert_eq!(script.imports[0].id, "src/b.ts");
		assert_eq!(script.imports[0].exported, None);
		assert!(script.unsplit[0].namespace);
		assert_eq!(script.unsplit[0].names, ["add", "all"]);
		assert_eq!(script.widgets.len(), 1);
		assert_eq!(script.widgets[0].name, "today");
		assert_eq!(script.widgets[0].title, "今日");
		assert_eq!(script.widgets[0].size, None);
	}

	/// 検査値が合っていても、項目の形が壊れていれば使わない。panic も大きな確保もしない。
	#[test]
	fn structural_damage_is_rejected_even_with_a_valid_checksum() {
		let (_, body) = parts();
		let text = String::from_utf8(body.clone()).unwrap();
		let cases = [
			// 残りより長い長さ、表せない長さ。
			text.replacen("8\nsrc/a.ts", "18446744073709551615\nsrc/a.ts", 1),
			text.replacen("8\nsrc/a.ts", "99999999999999999999999\nsrc/a.ts", 1),
			text.replacen("8\nsrc/a.ts", "7\nsrc/a.ts", 1),
			text.replacen("8\nsrc/a.ts", "-1\nsrc/a.ts", 1),
			// 真偽値でない印、数が足りない集計、余分な集計。
			text.replacen("1\n0\n", "1\n2\n", 1),
			text.replacen("5\n1,2,3", "3\n1,2", 1),
			text.replacen("5\n1,2,3", "7\n1,2,3,4", 1),
			text.replacen("5\n1,2,3", "5\n1,x,3", 1),
			// 実際より多い import の件数、少ない件数、末尾の余分な項目。
			text.replacen("1\n1\n3\n./b", "20\n18446744073709551615\n3\n./b", 1),
			text.replacen("1\n1\n3\n./b", "1\n2\n3\n./b", 1),
			text.replacen("1\n1\n3\n./b", "1\n0\n3\n./b", 1),
			format!("{text}0\n\n"),
			String::new(),
		];

		for (index, case) in cases.iter().enumerate() {
			assert_ne!(*case, text, "case {index} が元と同じ");
			assert!(
				decode(&sealed(case.as_bytes()), &INPUT).is_none(),
				"case {index}"
			);
		}

		// 末尾を 1 バイトずつ削っても、検査値を付け直しただけでは使えない。
		for length in 0..body.len() {
			assert!(
				decode(&sealed(&body[..length]), &INPUT).is_none(),
				"length {length}"
			);
		}
	}

	/// 入力のどれか 1 つが違えば使わない。
	#[test]
	fn any_different_input_is_rejected() {
		let (_, body) = parts();
		let bytes = sealed(&body);
		let other = |change: fn(&mut Input<'static>)| {
			let mut input = Input { ..INPUT };

			change(&mut input);
			decode(&bytes, &input).is_none()
		};

		assert!(decode(&bytes, &INPUT).is_some());
		assert!(other(|input| input.version = "w"));
		assert!(other(|input| input.id = "src/b.ts"));
		assert!(other(|input| input.entry = true));
		assert!(other(|input| input.source = "export const a = 2;\n"));
	}
}
