//! CSSの値を字句の木として持つ。`var()` を展開してから、プロパティごとに読む。

use std::collections::HashMap;
use std::rc::Rc;

use cssparser::{Parser, Token};

/// 値を構成する字句。空白は区切りとしてだけ働くので残さない。
#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
	Ident(Rc<str>),
	Str(Rc<str>),
	Hash(Rc<str>),
	Number(f32),
	/// 50%は0.5になる。
	Percent(f32),
	/// 単位は小文字にそろえる。
	Dim(f32, Rc<str>),
	Comma,
	Delim(char),
	/// 角括弧の中の名前の並び。Gridの線の名前に使う。
	Names(Vec<Rc<str>>),
	/// 関数。括弧だけの式は名前が空になる。
	Func(Rc<str>, Vec<Tok>),
}

/// 要素から見えるCSS変数。変更がなければ親と共有する。
pub type Vars = Rc<HashMap<Rc<str>, Vec<Tok>>>;

/// 変数の展開がこの長さを超えたら、増え続ける定義とみなして無効にする。
const MAX_EXPANDED: usize = 4096;
const MAX_DEPTH: usize = 32;

impl Tok {
	/// 識別子なら中身を返す。
	pub fn ident(&self) -> Option<&str> {
		match self {
			Self::Ident(name) => Some(name),
			_ => None,
		}
	}

	/// 識別子が `name` と等しいかを、大文字と小文字を区別せずに返す。
	pub fn is(&self, name: &str) -> bool {
		self.ident()
			.is_some_and(|ident| ident.eq_ignore_ascii_case(name))
	}
}

/// 区切り文字または終わりまでを字句にする。読めない字句があれば `None`。
pub fn read_tokens(parser: &mut Parser<'_>) -> Option<Vec<Tok>> {
	let mut out = Vec::new();

	while let Ok(token) = parser.next() {
		let token = token.clone();

		out.push(match token {
			Token::Ident(name) => Tok::Ident((&*name).into()),
			Token::QuotedString(text) => Tok::Str((&*text).into()),
			Token::Hash(text) | Token::IDHash(text) => Tok::Hash((&*text).into()),
			Token::Number { value, .. } => Tok::Number(value),
			Token::Percentage { unit_value, .. } => Tok::Percent(unit_value),
			Token::Dimension { value, unit, .. } => {
				Tok::Dim(value, unit.to_ascii_lowercase().into())
			}
			Token::Comma => Tok::Comma,
			Token::Delim(c) => Tok::Delim(c),
			Token::Function(name) => {
				Tok::Func(name.to_ascii_lowercase().into(), read_block(parser)?)
			}
			Token::UnquotedUrl(url) => Tok::Func("url".into(), vec![Tok::Str((&*url).into())]),
			Token::ParenthesisBlock => Tok::Func("".into(), read_block(parser)?),
			Token::SquareBracketBlock => Tok::Names(read_names(parser)?),
			_ => return None,
		});
	}

	Some(out)
}

/// 直前に開いた括弧の中を字句にする。
fn read_block(parser: &mut Parser<'_>) -> Option<Vec<Tok>> {
	parser
		.parse_nested_block(|parser| {
			read_tokens(parser).ok_or_else(cssparser::ParseError::<()>::unexpected_token)
		})
		.ok()
}

/// 直前に開いた角括弧の中の名前を読む。
fn read_names(parser: &mut Parser<'_>) -> Option<Vec<Rc<str>>> {
	let name = |token| match token {
		Tok::Ident(name) => Some(name),
		_ => None,
	};

	read_block(parser)?.into_iter().map(name).collect()
}

/// 文字列全体を字句にする。
pub fn tokenize(text: &str) -> Option<Vec<Tok>> {
	read_tokens(&mut Parser::new(text))
}

/// `var()` を含むかを返す。
pub fn has_var(tokens: &[Tok]) -> bool {
	tokens.iter().any(|token| match token {
		Tok::Func(name, args) => &**name == "var" || has_var(args),
		_ => false,
	})
}

/// 識別子 `keyword` を、関数の中も含めて探す。
pub fn has_keyword(tokens: &[Tok], keyword: &str) -> bool {
	tokens.iter().any(|token| match token {
		Tok::Func(_, args) => has_keyword(args, keyword),
		token => token.is(keyword),
	})
}

/// `cqw` などの、コンテナの大きさで決まる単位を含むかを返す。
pub fn has_container_unit(tokens: &[Tok]) -> bool {
	tokens.iter().any(|token| match token {
		Tok::Func(_, args) => has_container_unit(args),
		Tok::Dim(_, unit) => unit.starts_with("cq"),
		_ => false,
	})
}

/// `var()` を展開する。定義も代わりの値もない、または循環しているときは `None`。
pub fn expand_vars(tokens: &[Tok], vars: &Vars) -> Option<Vec<Tok>> {
	let mut out = Vec::new();

	expand_into(tokens, vars, 0, &mut out)?;
	Some(out)
}

/// 展開した結果を `out` に加える。
fn expand_into(tokens: &[Tok], vars: &Vars, depth: usize, out: &mut Vec<Tok>) -> Option<()> {
	if depth > MAX_DEPTH {
		return None;
	}

	for token in tokens {
		if out.len() > MAX_EXPANDED {
			return None;
		}

		match token {
			Tok::Func(name, args) if &**name == "var" => {
				expand_var(args, vars, depth, out)?;
			}
			Tok::Func(name, args) => {
				let mut inner = Vec::new();

				expand_into(args, vars, depth, &mut inner)?;
				out.push(Tok::Func(name.clone(), inner));
			}
			other => out.push(other.clone()),
		}
	}

	Some(())
}

/// 1つの `var(--name, 代わりの値)` を展開する。
fn expand_var(args: &[Tok], vars: &Vars, depth: usize, out: &mut Vec<Tok>) -> Option<()> {
	let name = args.first()?.ident()?;

	if let Some(value) = vars.get(name) {
		let start = out.len();

		if expand_into(value, vars, depth + 1, out).is_some() {
			return Some(());
		}

		out.truncate(start);
	}

	match args.get(1) {
		Some(Tok::Comma) => expand_into(&args[2..], vars, depth + 1, out),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 変数の一覧を作る。
	fn vars(list: &[(&str, &str)]) -> Vars {
		Rc::new(
			list.iter()
				.map(|(name, value)| ((*name).into(), tokenize(value).unwrap()))
				.collect(),
		)
	}

	/// 展開した結果が `expected` と同じかを確認する。
	fn check(input: &str, vars: &Vars, expected: Option<&str>) {
		let expanded = expand_vars(&tokenize(input).unwrap(), vars);

		assert_eq!(
			expanded,
			expected.map(|text| tokenize(text).unwrap()),
			"{input}"
		);
	}

	/// 変数が入れ子や代わりの値を含めて展開されることを確認する。
	#[test]
	fn vars_expand_with_nesting_and_fallbacks() {
		let vars = vars(&[("--a", "4px"), ("--b", "calc(var(--a) * 2)")]);

		check("var(--b) solid", &vars, Some("calc(4px * 2) solid"));
		check("var(--none, 1px 2px)", &vars, Some("1px 2px"));
		check("var(--none, var(--a))", &vars, Some("4px"));
		check("var(--none)", &vars, None);
	}

	/// 循環した定義と、倍々に増える定義で止まらないことを確認する。
	#[test]
	fn cyclic_and_exploding_vars_are_invalid() {
		check(
			"var(--a)",
			&vars(&[("--a", "var(--b)"), ("--b", "var(--a)")]),
			None,
		);
		let names: Vec<String> = (0..30).map(|i| format!("--v{i}")).collect();
		let values: Vec<String> = (0..30)
			.map(|i| match i {
				0 => "1px".to_owned(),
				_ => format!("var(--v{0}) var(--v{0})", i - 1),
			})
			.collect();
		let list: Vec<(&str, &str)> = names
			.iter()
			.zip(&values)
			.map(|(name, value)| (name.as_str(), value.as_str()))
			.collect();

		check("var(--v29)", &vars(&list), None);
	}
}
