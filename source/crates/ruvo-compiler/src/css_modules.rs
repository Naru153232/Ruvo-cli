//! `*.module.css` のクラス名をファイルごとの別名にする。
//!
//! 値の表記を変えないよう CSS は印字し直さず、セレクターの `.name` だけを書き換える。
//! `{` で終わる部分をセレクターとみなし、コメントと文字列は飛ばす。

use crate::module::{quote, to_function_body};

/// CSS Modules として扱う id かどうか。
pub(crate) fn is_css_module(id: &str) -> bool {
	id.ends_with(".module.css")
}

/// ファイル名で切り替える実行先。後のものほど優先するので、まとまりを先に並べる。
pub(crate) const PLATFORMS: [&str; 8] = [
	"mobile", "desktop", "ios", "android", "macos", "windows", "linux", "web",
];

/// `id` の端末別の版の id。`App.css` には `App.ios.css`、
/// `App.module.css` には `App.ios.module.css` が対応する。
pub(crate) fn variant(id: &str, platform: &str) -> String {
	let extension = if is_css_module(id) {
		".module.css"
	} else {
		".css"
	};
	let stem = &id[..id.len() - extension.len()];

	format!("{stem}.{platform}{extension}")
}

/// 端末別の版なら元のファイルの id。同じクラス名が同じ別名になるようにする。
fn base_id(id: &str) -> String {
	if let Some(stem) = id.strip_suffix(".module.css")
		&& let Some((base, platform)) = stem.rsplit_once('.')
		&& PLATFORMS.contains(&platform)
	{
		return format!("{base}.module.css");
	}

	id.to_string()
}

/// 書き換えた CSS と、含まれるクラス名を返す。
pub(crate) fn scope(id: &str, css: &str) -> (String, Vec<String>) {
	let suffix = suffix(id);
	let mut names: Vec<String> = Vec::new();
	let mut scoped = String::with_capacity(css.len());
	let mut copied = 0;

	for class in classes(css) {
		let name = unescape(&css[class.0..class.1]);

		if !names.contains(&name) {
			names.push(name);
		}

		scoped.push_str(&css[copied..class.1]);
		scoped.push_str(&suffix);
		copied = class.1;
	}

	scoped.push_str(&css[copied..]);

	(scoped, names)
}

/// `id` のクラス名の後ろに付ける文字列。
fn suffix(id: &str) -> String {
	format!("_{:08x}", hash(&base_id(id)))
}

/// クラス名の対応表を公開するモジュールのコード。
pub(crate) fn exports(id: &str, names: &[String]) -> String {
	let suffix = suffix(id);
	let entries: Vec<String> = (names.iter())
		.map(|name| format!("{}: {}", quote(name), quote(&format!("{name}{suffix}"))))
		.collect();
	let source = format!("export default {{ {} }};", entries.join(", "));

	to_function_body(&source)
}

/// セレクターにあるクラス名の `(開始, 終了)`。
fn classes(css: &str) -> Vec<(usize, usize)> {
	let bytes = css.as_bytes();
	let mut found = Vec::new();
	// 今の区切りで見つけた候補。`{` で終われば確定する。
	let mut pending = Vec::new();
	let mut at_rule = None;
	let mut i = 0;

	while i < bytes.len() {
		match bytes[i] {
			b'/' if bytes.get(i + 1) == Some(&b'*') => {
				i = css[i + 2..]
					.find("*/")
					.map_or(bytes.len(), |end| i + 4 + end);
				continue;
			}
			quote @ (b'"' | b'\'') => {
				i = string_end(bytes, i, quote);
				at_rule.get_or_insert(false);
				continue;
			}
			b'{' => {
				if at_rule != Some(true) {
					found.append(&mut pending);
				}

				(at_rule, _) = (None, pending.clear());
			}
			b';' | b'}' => (at_rule, _) = (None, pending.clear()),
			byte if !byte.is_ascii_whitespace() => {
				at_rule.get_or_insert(byte == b'@');

				if byte == b'.'
					&& bytes
						.get(i + 1)
						.is_some_and(|&b| starts_name(b) || b == b'\\')
				{
					let end = name_end(css, i + 1);

					pending.push((i + 1, end));
					i = end;
					continue;
				}
			}
			_ => {}
		}

		i += 1;
	}

	found
}

/// 引用符で始まる文字列の次の位置。
fn string_end(bytes: &[u8], start: usize, quote: u8) -> usize {
	let mut i = start + 1;

	while i < bytes.len() && bytes[i] != quote {
		i += if bytes[i] == b'\\' { 2 } else { 1 };
	}

	i + 1
}

/// `start` から始まるクラス名の次の位置。エスケープも名前に含める。
fn name_end(css: &str, start: usize) -> usize {
	let bytes = css.as_bytes();
	let mut i = start;

	while i < bytes.len() {
		if continues_name(bytes[i]) {
			i += 1;
		} else if bytes[i] == b'\\' {
			i += escape(&css[i + 1..]).1 + 1;
		} else {
			break;
		}
	}

	i
}

/// `\` の直後を読み、表す文字と使ったバイト数を返す。
/// 16 進は 6 桁までで、続く空白 1 つも含む。
fn escape(rest: &str) -> (char, usize) {
	let digits = (rest.bytes().take(6))
		.take_while(u8::is_ascii_hexdigit)
		.count();

	if digits == 0 {
		let next = rest.chars().next();

		return (next.unwrap_or('\u{fffd}'), next.map_or(0, char::len_utf8));
	}

	let code = u32::from_str_radix(&rest[..digits], 16).ok();
	let space = rest[digits..].starts_with([' ', '\t', '\n']);
	let value = code.and_then(char::from_u32).filter(|&c| c != '\0');

	(value.unwrap_or('\u{fffd}'), digits + usize::from(space))
}

/// エスケープを復号したクラス名。
fn unescape(name: &str) -> String {
	let mut decoded = String::new();
	let mut rest = name;

	while let Some(at) = rest.find('\\') {
		decoded.push_str(&rest[..at]);
		let (value, used) = escape(&rest[at + 1..]);

		decoded.push(value);
		rest = &rest[at + 1 + used..];
	}

	decoded + rest
}

/// クラス名の先頭になれるバイト。数字で始まる `.5` は数値。
fn starts_name(byte: u8) -> bool {
	byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'-') || !byte.is_ascii()
}

/// クラス名の続きになれるバイト。
fn continues_name(byte: u8) -> bool {
	starts_name(byte) || byte.is_ascii_digit()
}

/// id ごとに決まる短い値(FNV-1a)。実行のたびに同じになる。
fn hash(id: &str) -> u32 {
	id.bytes().fold(0x811c_9dc5, |hash, byte| {
		(hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
	})
}
