//! CSS の先頭にある `@import` を取り出す。
//!
//! Engine は `@import` を読まないので、compiler が参照先を import 元より先に並べて送り、
//! 文そのものは改行だけを残して消す。

use std::path::Path;

use crate::resolve::{is_css, resolve};

/// `@import` 文 1 つ。
#[derive(Clone)]
pub(crate) struct CssImport {
	pub specifier: String,
	/// 元のソースでの文の開始位置。
	pub offset: usize,
	/// url の後ろに書いた、layer、supports、media の条件。
	pub conditions: String,
}

/// 読み込む CSS を囲む、条件のブロック。外側の `@import` の条件ほど外に置く。
#[derive(Clone, Default)]
pub(crate) struct Wrap {
	open: String,
	close: String,
}

impl Wrap {
	/// 端末だけに当てる条件を作る。
	pub(crate) fn platform(name: &str) -> Self {
		Self {
			open: format!("@media (platform: {name}) {{"),
			close: "\n}".into(),
		}
	}

	/// 条件がないかを返す。
	pub(crate) fn is_empty(&self) -> bool {
		self.open.is_empty()
	}

	/// この条件の内側に、`inner` の条件を重ねる。
	pub(crate) fn then(&self, inner: &Self) -> Self {
		Self {
			open: format!("{}{}", self.open, inner.open),
			close: format!("{}{}", inner.close, self.close),
		}
	}

	/// CSS を条件で囲む。行番号は変えない。
	pub(crate) fn apply(&self, css: &str) -> String {
		format!("{}{css}{}", self.open, self.close)
	}

	/// 同じファイルを違う条件で読み込んだものを区別する id を返す。
	pub(crate) fn id(&self, file: &str) -> String {
		match self.is_empty() {
			true => file.to_owned(),
			false => format!("{file}?import={:016x}", hash(&self.open)),
		}
	}
}

/// 実行のたびに変わらない短い値を求める (FNV-1a)。
fn hash(text: &str) -> u64 {
	text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
		(hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
	})
}

/// `@import` の条件を、読み込む CSS を囲むブロックに直す。
///
/// 書く順は、CSS の決まりどおり、layer、supports、media。
pub(crate) fn wrap(importer: &str, import: &CssImport) -> Result<Wrap, String> {
	let mut rest = import.conditions.as_str();
	let mut wrap = Wrap::default();
	let mut add = |rule: String| {
		wrap = Wrap {
			open: rule,
			close: "\n}".into(),
		}
		.then(&wrap);
	};
	let unreadable = || format!("cannot read the @import conditions: {}", import.conditions);

	if let Some(after) = rest.get(5..).filter(|_| starts_with_word(rest, "layer")) {
		if after.starts_with('(') {
			let (name, after) = parenthesized(after).ok_or_else(unreadable)?;

			add(format!("@layer {name} {{"));
			rest = after;
		} else if after.is_empty() || after.starts_with(char::is_whitespace) {
			// 名前のないレイヤーは、参照先が読み込む CSS も同じレイヤーに入れるため、名前を付ける。
			let place = hash(&format!("{importer}:{}", import.offset));

			add(format!("@layer ruvo-import-{place:016x} {{"));
			rest = after;
		}
	}

	rest = rest.trim_start();

	if starts_with_word(rest, "supports(") {
		let (condition, after) = parenthesized(&rest["supports".len()..]).ok_or_else(unreadable)?;
		let is_condition = ["(", "not ", "not(", "selector("]
			.iter()
			.any(|head| starts_with_word(condition, head));

		add(match is_condition {
			true => format!("@supports {condition} {{"),
			false => format!("@supports ({condition}) {{"),
		});
		rest = after.trim_start();
	}

	if !rest.is_empty() {
		add(format!("@media {rest} {{"));
	}

	Ok(wrap)
}

/// 先頭の括弧の中身と、その後ろを返す。
fn parenthesized(text: &str) -> Option<(&str, &str)> {
	let mut depth = 0usize;

	for (at, c) in text.char_indices() {
		match c {
			'(' => depth += 1,
			')' => {
				depth = depth.checked_sub(1)?;

				if depth == 0 {
					return Some((text[1..at].trim(), &text[at + 1..]));
				}
			}
			_ => {}
		}
	}

	None
}

/// `importer` の `@import` が指す CSS の id。CSS では `./` のない指定も相対パス。
pub(crate) fn target(root: &Path, importer: &str, import: &CssImport) -> Result<String, String> {
	let specifier = import.specifier.as_str();

	if specifier.is_empty() || specifier.contains(':') || specifier.starts_with('/') {
		return Err(format!(
			"cannot @import \"{specifier}\": only local files are supported"
		));
	}

	let relative = if specifier.starts_with('.') {
		specifier.to_string()
	} else {
		format!("./{specifier}")
	};
	let id = resolve(root, importer, &relative)?;

	if !is_css(&id) {
		return Err(format!(
			"cannot @import \"{id}\": only CSS files are supported"
		));
	}

	Ok(id)
}

/// `source` から `@import` を取り除いた CSS と、取り除いた内容、`@import` より前に書いた
/// レイヤーの順番の指定を返す。
pub(crate) fn extract(source: &str) -> (String, Vec<CssImport>, String) {
	let mut css = String::with_capacity(source.len());
	let mut imports = Vec::new();
	let mut layers = String::new();
	let mut waiting = String::new();
	let (mut copied, mut at) = (0, 0);

	loop {
		at = skip_blank(source, at);
		let rest = &source[at..];
		let import = starts_with_word(rest, "@import");
		// `@import` の前に置けるのは `@charset` と `@layer a, b;` だけ。
		let allowed =
			import || starts_with_word(rest, "@charset") || starts_with_word(rest, "@layer");
		let Some((end, block)) = statement_end(rest).filter(|_| allowed) else {
			break;
		};

		if block {
			break;
		}

		if import {
			let (specifier, after) = url(rest["@import".len()..end].trim_end_matches(';').trim());

			imports.push(CssImport {
				specifier,
				offset: at,
				conditions: after.trim().to_owned(),
			});
			// 読み込む CSS より先にレイヤーの順番を決めるため、import 元より前へ送る。
			layers.push_str(&std::mem::take(&mut waiting));
			css.push_str(&source[copied..at]);
			css.extend(rest[..end].matches('\n'));
			copied = at + end;
		} else if starts_with_word(rest, "@layer") {
			waiting.push_str(&rest[..end]);
		}

		at += end;
	}

	css.push_str(&source[copied..]);
	(css, imports, layers)
}

/// 大文字小文字を区別せず、`word` で始まるかを調べる。
fn starts_with_word(text: &str, word: &str) -> bool {
	text.get(..word.len())
		.is_some_and(|head| head.eq_ignore_ascii_case(word))
}

/// 空白とコメントを飛ばした位置。
fn skip_blank(source: &str, mut at: usize) -> usize {
	loop {
		let rest = &source[at..];
		let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');

		at += rest.len() - trimmed.len();
		let Some(comment) = trimmed.strip_prefix("/*") else {
			return at;
		};

		at += comment.find("*/").map_or(trimmed.len(), |end| end + 4);
	}
}

/// 文が終わる位置と、`{` で始まるブロックかどうか。引用符と括弧の中の `;` は数えない。
fn statement_end(text: &str) -> Option<(usize, bool)> {
	let mut quote = None;
	let mut depth = 0usize;
	let mut escaped = false;

	for (i, c) in text.char_indices() {
		if escaped {
			escaped = false;
		} else if c == '\\' {
			escaped = true;
		} else if let Some(open) = quote {
			quote = (c != open).then_some(open);
		} else {
			match c {
				'"' | '\'' => quote = Some(c),
				'(' => depth += 1,
				')' => depth = depth.saturating_sub(1),
				';' if depth == 0 => return Some((i + 1, false)),
				'{' if depth == 0 => return Some((i, true)),
				_ => {}
			}
		}
	}

	Some((text.len(), false))
}

/// `"x"`、`url(x)`、`url("x")` の中身と、その後ろの文字列。
fn url(text: &str) -> (String, &str) {
	let (inner, after) = if starts_with_word(text, "url(") {
		let body = &text[4..];
		let end = body.find(')').unwrap_or(body.len());

		(body[..end].trim(), body.get(end + 1..).unwrap_or(""))
	} else {
		let quote = text.chars().next().filter(|c| matches!(c, '"' | '\''));
		let end = quote
			.and_then(|q| text[1..].find(q))
			.map_or(0, |end| end + 2);

		(&text[..end], &text[end..])
	};
	let name = inner.trim_matches(['"', '\'']);

	(name.to_string(), after)
}
