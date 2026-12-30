//! `::before` と `::after` の `content` の値。文字列、`attr()`、その連結を読む。

use super::token::Tok;

/// 値の書き方が使えるかを返す。`var()` は展開してから調べる。
pub fn is_valid(value: &[Tok]) -> bool {
	matches!(value, [token] if token.is("none") || token.is("normal"))
		|| evaluate(value, |_| None).is_some()
}

/// 値を、表示する文字列にする。`none`、`normal`、読めない値は `None` で、箱を作らない。
/// `attribute` は、もとの要素の属性の値を返す。
pub fn evaluate(value: &[Tok], attribute: impl Fn(&str) -> Option<String>) -> Option<String> {
	if value.is_empty() {
		return None;
	}

	let mut text = String::new();

	for token in value {
		match token {
			Tok::Str(part) => text.push_str(part),
			Tok::Func(name, args) if &**name == "attr" => {
				let (name, fallback) = match args.as_slice() {
					[Tok::Ident(name)] => (name, ""),
					[Tok::Ident(name), Tok::Comma, Tok::Str(fallback)] => (name, &**fallback),
					_ => return None,
				};

				match attribute(name) {
					Some(found) => text.push_str(&found),
					None => text.push_str(fallback),
				}
			}
			_ => return None,
		}
	}

	Some(text)
}
