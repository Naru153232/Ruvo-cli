//! `@supports` の条件。読んだ時点で成り立つかが決まる。

use cssparser::{ParseError, Parser, Token};

use super::selector::parse_list;
use super::sheet::is_supported;

type Result<T> = std::result::Result<T, ParseError<()>>;

/// 条件全体を読み、成り立つかを返す。条件の形が正しくなければ `None`。
pub fn evaluate(condition: &str) -> Option<bool> {
	let mut parser = Parser::new(condition);

	parser.parse_entirely(read).ok()
}

/// `not A`、`A and B`、`A or B` を読む。`and` と `or` は混ぜられない。
fn read(parser: &mut Parser<'_>) -> Result<bool> {
	if parser.try_parse(|p| p.expect_ident_matching("not")).is_ok() {
		return Ok(!term(parser)?);
	}

	let mut value = term(parser)?;
	let mut joiner = None;

	while !parser.is_exhausted() {
		let word = parser.expect_ident()?.to_ascii_lowercase();
		let is_and = match &*word {
			"and" => true,
			"or" => false,
			_ => return Err(ParseError::unexpected_token()),
		};

		if joiner.replace(is_and).is_some_and(|old| old != is_and) {
			return Err(ParseError::unexpected_token());
		}

		let next = term(parser)?;

		value = if is_and { value && next } else { value || next };
	}

	Ok(value)
}

/// 括弧で囲んだ条件か宣言、または `selector()` を読む。
fn term(parser: &mut Parser<'_>) -> Result<bool> {
	match parser.next()?.clone() {
		Token::ParenthesisBlock => parser.parse_nested_block(|parser| {
			if let Ok(value) = parser.try_parse(|p| p.parse_entirely(read)) {
				return Ok(value);
			}

			let start = parser.position();

			while parser.next().is_ok() {}

			Ok(is_supported(parser.slice_from(start)))
		}),
		Token::Function(name) if name.eq_ignore_ascii_case("selector") => parser
			.parse_nested_block(|parser| {
				let found = parse_list(parser, None).is_ok();

				while parser.next().is_ok() {}

				Ok(found)
			}),
		_ => Err(ParseError::unexpected_token()),
	}
}
