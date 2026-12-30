//! CSS の `url()` が指すプロジェクト内のファイルを、import と同じ素材の id に置き換える。
//!
//! Engine は `url("ruvo-asset:<id>")` の形だけを読むので、相対パスはここで解決し、
//! 指した画像やフォントは素材として一緒に送る。`data:` や `https:` などは書き換えない。

use std::path::Path;

use ruvo_protocol::ASSET_PREFIX;

use crate::assets::is_asset;
use crate::resolve::resolve;

/// CSS の中の、プロジェクト内のファイルを指す `url()` 一つ。
#[derive(Clone)]
pub(crate) struct CssUrl {
	/// 書かれた指定。`?` と `#` から後ろは除いてある。
	pub specifier: String,
	/// `url(` の開始位置。
	pub start: usize,
	/// 閉じ括弧の次の位置。
	pub end: usize,
}

/// `css` から、書き換えの対象になる `url()` を前から順に集める。コメントと文字列の中は飛ばす。
pub(crate) fn find(css: &str) -> Vec<CssUrl> {
	let bytes = css.as_bytes();
	let mut found = Vec::new();
	let mut at = 0;

	while at < bytes.len() {
		let rest = &css[at..];

		// コメントは閉じるまで飛ばす。
		if let Some(comment) = rest.strip_prefix("/*") {
			at += comment.find("*/").map_or(rest.len(), |end| end + 4);
			continue;
		}

		// `url()` の外の文字列は、その中の `url(` を数えないように飛ばす。
		if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
			at += string_end(rest, quote).unwrap_or(rest.len());
			continue;
		}

		if is_url_start(css, at)
			&& let Some(url) = read_url(css, at)
		{
			at = url.end;

			if is_local(&url.specifier) {
				found.push(url);
			}

			continue;
		}

		at += rest.chars().next().map_or(1, char::len_utf8);
	}

	found
}

/// `at` から `url(` が始まり、その前が名前の一部ではないか。
fn is_url_start(css: &str, at: usize) -> bool {
	let head = css
		.get(at..at + 4)
		.is_some_and(|head| head.eq_ignore_ascii_case("url("));
	let separate = css[..at]
		.chars()
		.next_back()
		.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_' || c == '\\'));

	head && separate
}

/// `quote` で始まる文字列の、閉じる引用符の次の位置。エスケープした引用符は飛ばす。
fn string_end(text: &str, quote: char) -> Option<usize> {
	let mut escaped = false;

	for (i, c) in text.char_indices().skip(1) {
		if escaped {
			escaped = false;
		} else if c == '\\' {
			escaped = true;
		} else if c == quote {
			return Some(i + c.len_utf8());
		} else if c == '\n' {
			return None;
		}
	}

	None
}

/// `at` から始まる `url(...)` を読む。形が崩れているときは None にして、Engine と検査に任せる。
fn read_url(css: &str, at: usize) -> Option<CssUrl> {
	let open = at + 4;
	let body = &css[open..];
	let leading = body.len() - body.trim_start().len();
	let inside = &body[leading..];

	let (value, after) = match inside.chars().next()? {
		quote @ ('"' | '\'') => {
			let end = string_end(inside, quote)?;

			(&inside[1..end - 1], open + leading + end)
		}
		_ => {
			let end = inside.find(')')?;
			let value = inside[..end].trim_end();

			// 括弧で閉じない値や、空白を含む値は CSS として正しくない。
			if value.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(')) {
				return None;
			}

			(value, open + leading + end)
		}
	};

	let tail = &css[after..];
	let close = tail.len() - tail.trim_start().len();

	if !tail[close..].starts_with(')') {
		return None;
	}

	let specifier = value
		.split(['?', '#'])
		.next()
		.unwrap_or_default()
		.to_string();

	Some(CssUrl {
		// `#` だけの指定(SVG の参照など)は空になり、対象から外れる。
		specifier: if value.starts_with('#') {
			String::new()
		} else {
			specifier
		},
		start: at,
		end: after + close + 1,
	})
}

/// プロジェクト内のファイルを指す指定か。`data:` や `https:`、`//host` は外のもの。
fn is_local(specifier: &str) -> bool {
	// WOFF は読めない。書き換えずに残し、`@font-face` の次の指定を Engine に選ばせる。
	let woff = specifier.rsplit_once('.').is_some_and(|(_, extension)| {
		extension.eq_ignore_ascii_case("woff") || extension.eq_ignore_ascii_case("woff2")
	});

	!specifier.is_empty() && !specifier.contains(':') && !specifier.starts_with("//") && !woff
}

/// `importer` の `url()` が指す素材の id。CSS では `./` のない指定も相対パス。
pub(crate) fn target(root: &Path, importer: &str, specifier: &str) -> Result<String, String> {
	if specifier.starts_with('/') {
		return Err(format!(
			"url(\"{specifier}\") cannot be loaded. Write a path relative to the CSS file"
		));
	}

	if specifier.contains('\\') {
		return Err(format!(
			"Escapes in url(\"{specifier}\") are not supported. Write the file name as is"
		));
	}

	let relative = if specifier.starts_with('.') {
		specifier.to_string()
	} else {
		format!("./{specifier}")
	};
	let id = resolve(root, importer, &relative)?;

	if !is_asset(&id) {
		return Err(format!(
			"url(\"{specifier}\") can only load images, fonts, audio and video (\"{id}\")"
		));
	}

	Ok(id)
}

/// `urls` の各範囲を、対応する `targets` の素材を指す `url("ruvo-asset:<id>")` に置き換える。
pub(crate) fn replace(css: &str, urls: &[CssUrl], targets: &[String]) -> String {
	let mut result = String::with_capacity(css.len());
	let mut copied = 0;

	for (url, id) in urls.iter().zip(targets) {
		let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");

		result.push_str(&css[copied..url.start]);
		result.push_str(&format!("url(\"{ASSET_PREFIX}{escaped}\")"));
		copied = url.end;
	}

	result.push_str(&css[copied..]);
	result
}
