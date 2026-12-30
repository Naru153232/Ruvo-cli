//! `@font-face` の記述子を読む。読み込めるのはアプリに同梱したファイルと端末の書体だけ。

use std::rc::Rc;

use cssparser::{Delimiter, ParseError, Parser};
use ruvo_platform::FontFace;
use ruvo_protocol::ASSET_PREFIX;

use super::media::Media;
use super::token::{Tok, tokenize};

/// `@font-face` 一つ。
#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceRule {
	pub face: FontFace,
	/// `src` に書いた順の、使える指定。
	pub sources: Vec<FaceSource>,
	/// すべて成り立つときだけ使う。
	pub media: Vec<Rc<Media>>,
}

/// `src` の指定一つ。
#[derive(Debug, Clone, PartialEq)]
pub enum FaceSource {
	/// 同梱した素材の id。
	Asset(String),
	/// `local()` の名前。
	Local(String),
}

/// 記述子の行 (0 から)、小文字の名前、値の文字列。
pub(super) type Descriptor = (u32, String, String);

/// ブロックの中を記述子に分ける。値は `U+4E00-9FFF` を壊さないように文字列のまま持つ。
pub(super) fn read_descriptors(parser: &mut Parser<'_>) -> Vec<Descriptor> {
	let mut found = Vec::new();

	while !parser.is_exhausted() {
		parser.skip_whitespace();

		let line = parser.current_source_location().line;
		let read = parser.parse_until_after(Delimiter::Semicolon, |parser| {
			let name = parser.expect_ident_cloned()?.to_ascii_lowercase();

			parser.expect_colon()?;

			let start = parser.position();

			while parser.next().is_ok() {}

			let value = parser.slice_from(start).trim().to_owned();

			Ok::<_, ParseError<()>>((name, value))
		});

		if let Ok((name, value)) = read {
			found.push((line, name, value));
		}
	}

	found
}

impl FontFaceRule {
	/// 記述子から書体を作り、使えない部分の行と説明も返す。
	pub(super) fn parse(
		descriptors: &[Descriptor],
		media: &[Rc<Media>],
		line: u32,
	) -> (Option<Self>, Vec<(u32, String)>) {
		let mut face = FontFace {
			family: String::new(),
			weight: None,
			italic: None,
			unicode_range: Vec::new(),
		};
		let mut sources = Vec::new();
		let mut problems = Vec::new();

		for (line, name, value) in descriptors {
			let read = match name.as_str() {
				"font-family" => family(value).map(|family| face.family = family),
				"src" => {
					sources = read_sources(value, *line, &mut problems);
					Some(())
				}
				"font-weight" => weight(value).map(|weight| face.weight = weight),
				"font-style" => style(value).map(|italic| face.italic = italic),
				"unicode-range" => unicode_range(value).map(|range| face.unicode_range = range),
				// 同梱した書体はすぐに使えるので、読み込み中の見せ方は関係しない。
				"font-display" => Some(()),
				_ => None,
			};

			if read.is_none() {
				let message = format!("Unsupported value: @font-face {name}: {value}");

				problems.push((*line, message));
			}
		}

		if face.family.is_empty() || sources.is_empty() {
			// 行ごとの説明があれば、重ねて知らせない。
			if problems.is_empty() || face.family.is_empty() {
				let message = "Unsupported value: @font-face needs font-family and a local src";

				problems.push((line, message.to_owned()));
			}

			// 名前か中身がなければ使えない。
			problems.truncate(1);
			return (None, problems);
		}

		let rule = Self {
			face,
			sources,
			media: media.to_vec(),
		};

		(Some(rule), problems)
	}
}

/// 引用符の付いた名前か、識別子の並び。
fn family(value: &str) -> Option<String> {
	match tokenize(value)?.as_slice() {
		[Tok::Str(name)] => Some(name.to_string()),
		tokens => {
			let words: Vec<_> = tokens.iter().map(Tok::ident).collect::<Option<_>>()?;

			(!words.is_empty()).then(|| words.join(" "))
		}
	}
}

/// `src` の使える指定を返す。WOFF は、ほかに使える指定があれば何も知らせずに飛ばす。
fn read_sources(value: &str, line: u32, problems: &mut Vec<(u32, String)>) -> Vec<FaceSource> {
	let mut sources = Vec::new();
	let mut woff = false;
	let tokens = tokenize(value).unwrap_or_default();

	for item in tokens.split(|token| *token == Tok::Comma) {
		let Some(Tok::Func(name, args)) = item.first() else {
			continue;
		};

		match (&**name, args.as_slice()) {
			("url", [Tok::Str(url)]) => match url.strip_prefix(ASSET_PREFIX) {
				Some(id) => sources.push(FaceSource::Asset(id.to_owned())),
				None if url.to_ascii_lowercase().contains(".woff") => woff = true,
				None => problems.push((
					line,
					format!("Unsupported value: @font-face src: only local files, not url({url})"),
				)),
			},
			("local", _) => {
				let name = match args.as_slice() {
					[Tok::Str(name)] => Some(name.to_string()),
					words => (words.iter().map(Tok::ident))
						.collect::<Option<Vec<_>>>()
						.map(|words| words.join(" ")),
				};

				sources.extend(name.filter(|name| !name.is_empty()).map(FaceSource::Local));
			}
			_ => {}
		}
	}

	if sources.is_empty() && woff {
		let message = "Unsupported value: @font-face src: WOFF is not supported, use TTF or OTF";

		problems.push((line, message.to_owned()));
	}

	sources
}

/// 太さか、その範囲。`auto` はファイルの値を使う。
fn weight(value: &str) -> Option<Option<(u16, u16)>> {
	let number = |token: &Tok| match token {
		Tok::Number(value) if (1.0..=1000.0).contains(value) => Some(value.round() as u16),
		token if token.is("normal") => Some(400),
		token if token.is("bold") => Some(700),
		_ => None,
	};

	match tokenize(value)?.as_slice() {
		[token] if token.is("auto") => Some(None),
		[one] => number(one).map(|one| Some((one, one))),
		[low, high] => {
			let (low, high) = (number(low)?, number(high)?);

			Some(Some((low.min(high), low.max(high))))
		}
		_ => None,
	}
}

/// 斜体かを返す。`oblique` の角度は区別しない。
fn style(value: &str) -> Option<Option<bool>> {
	let tokens = tokenize(value)?;
	let first = tokens.first()?;

	if first.is("auto") {
		Some(None)
	} else if first.is("normal") {
		Some(Some(false))
	} else if first.is("italic") || first.is("oblique") {
		Some(Some(true))
	} else {
		None
	}
}

/// `U+0000-00FF, U+4??` の形の一覧を読む。
fn unicode_range(value: &str) -> Option<Vec<(u32, u32)>> {
	value
		.split(',')
		.map(|item| {
			let item = item.trim();
			let digits = item
				.strip_prefix("U+")
				.or_else(|| item.strip_prefix("u+"))?;
			let (low, high) = match digits.split_once('-') {
				Some((low, high)) => (low.to_owned(), high.to_owned()),
				None => (digits.replace('?', "0"), digits.replace('?', "F")),
			};
			let low = u32::from_str_radix(&low, 16).ok()?;
			let high = u32::from_str_radix(&high, 16).ok()?;

			(low <= high && high <= 0x10_FFFF).then_some((low, high))
		})
		.collect()
}
