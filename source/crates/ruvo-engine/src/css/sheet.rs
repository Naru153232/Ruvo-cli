//! スタイルシートの解析。読めない部分は飛ばし、行番号付きの警告として返す。

use std::rc::Rc;

use cssparser::{Delimiter, ParseError, Parser, Token};
use ruvo_platform::{Size, Viewport};

use super::apply::{Applied, Context, apply};
use super::container::Container;
use super::content;
use super::font_face::{FontFaceRule, read_descriptors};
use super::media::Media;
use super::selector::{PseudoElement, Selector, parse_list};
use super::style::Style;
use super::supports;
use super::token::{Tok, has_var, read_tokens, tokenize};
use super::value::Units;

type Result<T> = std::result::Result<T, ParseError<()>>;

/// 1つのCSSファイル。
#[derive(Debug, Default)]
pub struct Sheet {
	pub rules: Vec<Rule>,
	pub keyframes: Vec<Keyframes>,
	/// `@layer` の名前。外側の層も含め、現れた順に重なりなく並べる。
	pub layers: Vec<Rc<str>>,
	/// `@font-face` の書体。書いた順に並べる。
	pub font_faces: Vec<FontFaceRule>,
	pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
	pub selectors: Rc<[Selector]>,
	/// すべて成り立つときだけ使う。
	pub media: Vec<Rc<Media>>,
	/// すべて成り立つときだけ使う。要素ごとに調べる。
	pub containers: Vec<Rc<Container>>,
	/// `@layer` の名前。入れ子は `外側.内側` とする。
	pub layer: Option<Rc<str>>,
	pub declarations: Rc<[Declaration]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
	pub name: Rc<str>,
	pub value: Vec<Tok>,
	pub important: bool,
	pub has_var: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keyframes {
	pub name: Rc<str>,
	/// 書かれた `@layer` の名前。
	pub layer: Option<Rc<str>>,
	/// 位置(0から1)の昇順。
	pub frames: Vec<(f32, Rc<[Declaration]>)>,
}

/// 読めなかった部分の説明。行は1から数える。
#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
	pub line: u32,
	pub message: String,
}

/// 入れ子の外側から受け継ぐ条件。
#[derive(Clone, Default)]
struct Scope {
	outer: Option<Rc<[Selector]>>,
	media: Vec<Rc<Media>>,
	containers: Vec<Rc<Container>>,
	layer: Option<Rc<str>>,
	/// このルールを書いた行。警告に使う。
	line: u32,
}

/// 名前のない `@layer` に付ける名前の始まり。
pub const ANONYMOUS: char = ' ';

/// CSSを読む。失敗はせず、読めなかった部分は警告に入る。
pub fn parse_sheet(css: &str) -> Sheet {
	let mut sheet = Sheet::default();

	sheet.parse_rules(&mut Parser::new(css), &Scope::default());
	sheet
}

/// `style` 属性の宣言を読む。
pub fn parse_inline(css: &str) -> (Rc<[Declaration]>, Vec<Warning>) {
	let mut sheet = Sheet::default();
	let declarations = sheet.parse_body(&mut Parser::new(css), None);

	(declarations.into(), sheet.warnings)
}

impl Sheet {
	/// 警告を加える。
	fn warn(&mut self, line: u32, message: impl Into<String>) {
		self.warnings.push(Warning {
			line: line + 1,
			message: message.into(),
		});
	}

	/// ルールの並びを終わりまで読む。
	fn parse_rules(&mut self, parser: &mut Parser<'_>, scope: &Scope) {
		while !parser.is_exhausted() {
			let at_rule = parser.try_parse(|parser| match parser.next()? {
				Token::AtKeyword(name) => Ok(name.to_ascii_lowercase()),
				_ => Err(ParseError::<()>::unexpected_token()),
			});

			match at_rule {
				Ok(name) => self.parse_at_rule(&name, parser, scope),
				Err(_) => self.parse_style_rule(parser, scope),
			}
		}
	}

	/// `@media` などを読む。
	fn parse_at_rule(&mut self, name: &str, parser: &mut Parser<'_>, scope: &Scope) {
		let line = parser.current_source_location().line;
		let delimiters = Delimiter::CurlyBracketBlock | Delimiter::Semicolon;
		let prelude = parser
			.parse_until_before(delimiters, |parser| {
				let start = parser.position();

				while parser.next().is_ok() {}

				Ok::<_, ParseError<()>>(parser.slice_from(start).trim().to_owned())
			})
			.unwrap_or_default();
		let has_block = matches!(parser.next(), Ok(Token::CurlyBracketBlock));

		match (name, has_block) {
			// `:` は字句に含めないので、読む前に空白へ置き換える。
			("media", true) => {
				let media = tokenize(&prelude.replace(':', " ")).map(|t| Media::parse(&t));

				// 読めない条件があっても、残りの条件だけで成り立つことがある。
				if media.as_ref().is_none_or(Media::has_unknown) {
					self.warn(line, format!("Unsupported condition: @media {prelude}"));
				}

				let Some(media) = media.filter(|media| !media.is_unknown()) else {
					return;
				};
				let mut scope = scope.clone();

				scope.media.push(Rc::new(media));
				self.parse_block(parser, &scope);
			}
			("supports", true) => match supports::evaluate(&prelude) {
				Some(true) => self.parse_block(parser, scope),
				// 読まなかったブロックは、次を読むときに飛ばされる。
				Some(false) => {}
				None => self.warn(
					line,
					format!("Unsupported condition, cannot read: @supports {prelude}"),
				),
			},
			("container", true) => {
				let Some(container) = Container::parse(&prelude) else {
					return self.warn(line, format!("Unsupported condition: @container {prelude}"));
				};
				let mut scope = scope.clone();

				scope.containers.push(Rc::new(container));
				self.parse_block(parser, &scope);
			}
			("keyframes", true) => {
				let keyframes = parser.parse_nested_block(|parser| {
					Ok::<_, ParseError<()>>(self.parse_keyframes(&prelude, parser, scope))
				});

				self.keyframes.extend(keyframes);
			}
			("layer", _) => {
				let names: Option<Vec<_>> = prelude.split(',').map(layer_name).collect();

				match (names, has_block) {
					(_, true) if prelude.is_empty() => {
						// 名前のない層は、書いた場所ごとに別の層にする。空白で始まる名前は書けない。
						let name = format!("{ANONYMOUS}{}", self.layers.len());
						let layer = self.add_layer(scope, &name);

						self.parse_block(parser, &layer);
					}
					(Some(names), true) if names.len() == 1 => {
						let layer = self.add_layer(scope, &names[0]);

						self.parse_block(parser, &layer);
					}
					(Some(names), false) => {
						for name in &names {
							self.add_layer(scope, name);
						}
					}
					_ => self.warn(line, format!("Cannot read a name: @layer {prelude}")),
				}
			}
			("font-face", true) => {
				let descriptors = parser
					.parse_nested_block(|parser| Ok::<_, ParseError<()>>(read_descriptors(parser)))
					.unwrap_or_default();
				let (face, problems) = FontFaceRule::parse(&descriptors, &scope.media, line);

				for (line, message) in problems {
					self.warn(line, message);
				}

				self.font_faces.extend(face);
			}
			("charset", false) => {}
			_ => self.warn(line, format!("Unsupported rule: @{name}")),
		}
	}

	/// `scope` の中の層を、外側の層とともに登録し、その層の中の条件を返す。
	fn add_layer(&mut self, scope: &Scope, name: &str) -> Scope {
		let mut layer = scope.layer.clone();

		for part in name.split('.') {
			let path: Rc<str> = match &layer {
				Some(outer) => format!("{outer}.{part}").into(),
				None => part.into(),
			};

			if !self.layers.contains(&path) {
				self.layers.push(path.clone());
			}

			layer = Some(path);
		}

		Scope {
			layer,
			..scope.clone()
		}
	}

	/// 条件付きのブロックの中を読む。入れ子の中なら宣言も書ける。
	fn parse_block(&mut self, parser: &mut Parser<'_>, scope: &Scope) {
		let _ = parser.parse_nested_block(|parser| {
			match scope.outer.clone() {
				Some(outer) => {
					let declarations = self.parse_body(parser, Some(scope));

					self.push_rule(outer, scope, declarations);
				}
				None => self.parse_rules(parser, scope),
			}

			Ok::<_, ParseError<()>>(())
		});
	}

	/// 通常のルールを読む。
	fn parse_style_rule(&mut self, parser: &mut Parser<'_>, scope: &Scope) {
		parser.skip_whitespace();
		let line = parser.current_source_location().line;
		let start = parser.position();
		let selectors = parser.parse_until_before(Delimiter::CurlyBracketBlock, |parser| {
			parse_list(parser, scope.outer.as_ref())
		});
		let text = parser.slice_from(start).trim().to_owned();

		if !matches!(parser.next(), Ok(Token::CurlyBracketBlock)) {
			return self.warn(line, format!("Malformed rule: {text}"));
		}

		let Ok(selectors) = selectors else {
			return self.warn(line, format!("Unsupported selector: {text}"));
		};
		let inner = Scope {
			outer: Some(selectors.into()),
			media: scope.media.clone(),
			containers: scope.containers.clone(),
			layer: scope.layer.clone(),
			line,
		};

		self.parse_block(parser, &inner);
	}

	/// 宣言があるときだけルールを加える。
	fn push_rule(
		&mut self,
		selectors: Rc<[Selector]>,
		scope: &Scope,
		declarations: Vec<Declaration>,
	) {
		if declarations.is_empty() {
			return;
		}

		if selectors.iter().all(|selector| selector.pseudo.is_none()) {
			let own = self.without_content(scope.line, declarations);

			if !own.is_empty() {
				self.add_rule(selectors, scope, own);
			}

			return;
		}

		// 擬似要素のあるセレクターは宣言の意味が違うので、別のルールに分ける。
		for pseudo in [
			None,
			Some(PseudoElement::Placeholder),
			Some(PseudoElement::Selection),
			Some(PseudoElement::Before),
			Some(PseudoElement::After),
		] {
			let matched: Vec<Selector> = selectors
				.iter()
				.filter(|selector| selector.pseudo == pseudo)
				.cloned()
				.collect();

			if matched.is_empty() {
				continue;
			}

			let own = match pseudo {
				// 箱を作る擬似要素の宣言は、そのまま使う。
				Some(pseudo) if pseudo.generated().is_some() => declarations.clone(),
				Some(pseudo) => self.pseudo_declarations(pseudo, scope.line, &declarations),
				None => self.without_content(scope.line, declarations.clone()),
			};

			if !own.is_empty() {
				self.add_rule(matched.into(), scope, own);
			}
		}
	}

	/// 要素自身の宣言から、`::before` と `::after` だけで使える `content` を除く。
	fn without_content(
		&mut self,
		line: u32,
		mut declarations: Vec<Declaration>,
	) -> Vec<Declaration> {
		let count = declarations.len();

		declarations.retain(|declaration| &*declaration.name != "content");

		if declarations.len() != count {
			self.warn(
				line,
				"Unsupported value: content works only in ::before and ::after",
			);
		}

		declarations
	}

	/// ルールを1つ加える。
	fn add_rule(
		&mut self,
		selectors: Rc<[Selector]>,
		scope: &Scope,
		declarations: Vec<Declaration>,
	) {
		self.rules.push(Rule {
			selectors,
			media: scope.media.clone(),
			containers: scope.containers.clone(),
			layer: scope.layer.clone(),
			declarations: declarations.into(),
		});
	}

	/// 擬似要素の宣言を、要素が持つプロパティに置き換える。使えない宣言は警告にする。
	fn pseudo_declarations(
		&mut self,
		pseudo: PseudoElement,
		line: u32,
		declarations: &[Declaration],
	) -> Vec<Declaration> {
		let mut own = Vec::new();

		for declaration in declarations {
			let name = match (pseudo, &*declaration.name) {
				(PseudoElement::Placeholder, "color") => "-ruvo-placeholder-color",
				(PseudoElement::Selection, "background-color" | "background") => {
					"-ruvo-selection-color"
				}
				_ => {
					self.warn(
						line,
						format!(
							"Unsupported pseudo-element declaration: {}",
							declaration.name
						),
					);
					continue;
				}
			};

			own.push(Declaration {
				name: name.into(),
				..declaration.clone()
			});
		}

		own
	}

	/// 宣言の並びを読む。`scope` があれば入れ子のルールも読む。
	///
	/// 入れ子のルールは外側より後に効くよう、それまでの宣言を先に登録する。
	fn parse_body(&mut self, parser: &mut Parser<'_>, scope: Option<&Scope>) -> Vec<Declaration> {
		let mut declarations = Vec::new();

		loop {
			while parser.try_parse(|parser| parser.expect_semicolon()).is_ok() {}

			if parser.is_exhausted() {
				return declarations;
			}

			match scope {
				Some(scope) if starts_rule(parser) => {
					if let Some(outer) = &scope.outer {
						let done = std::mem::take(&mut declarations);

						self.push_rule(outer.clone(), scope, done);
					}

					self.parse_nested_rule(parser, scope);
				}
				_ => declarations.extend(self.parse_declaration(parser)),
			}
		}
	}

	/// 入れ子のルールを1つ読む。
	fn parse_nested_rule(&mut self, parser: &mut Parser<'_>, scope: &Scope) {
		let at_rule = parser.try_parse(|parser| match parser.next()? {
			Token::AtKeyword(name) => Ok(name.to_ascii_lowercase()),
			_ => Err(ParseError::<()>::unexpected_token()),
		});

		match at_rule {
			Ok(name) => self.parse_at_rule(&name, parser, scope),
			Err(_) => self.parse_style_rule(parser, scope),
		}
	}

	/// `name: value;` を1つ読む。使えない宣言は警告にする。
	fn parse_declaration(&mut self, parser: &mut Parser<'_>) -> Option<Declaration> {
		parser.skip_whitespace();
		let line = parser.current_source_location().line;
		let start = parser.position();
		let read = parser.parse_until_after(Delimiter::Semicolon, read_declaration);
		let text = parser
			.slice_from(start)
			.trim()
			.trim_end_matches(';')
			.to_owned();
		let Ok(declaration) = read else {
			self.warn(line, format!("Cannot read the declaration: {text}"));
			return None;
		};

		match check(&declaration) {
			Applied::Yes => return Some(declaration),
			Applied::InvalidValue => self.warn(line, format!("Unsupported value: {text}")),
			Applied::UnknownProperty => {
				self.warn(line, format!("Unsupported property: {}", declaration.name));
			}
		}

		None
	}

	/// `@keyframes` の中を読む。
	fn parse_keyframes(&mut self, name: &str, parser: &mut Parser<'_>, scope: &Scope) -> Keyframes {
		let mut frames: Vec<(f32, Rc<[Declaration]>)> = Vec::new();

		while !parser.is_exhausted() {
			let line = parser.current_source_location().line;
			let positions = parser.parse_until_before(Delimiter::CurlyBracketBlock, |parser| {
				parser.parse_comma_separated(keyframe_position)
			});

			if !matches!(parser.next(), Ok(Token::CurlyBracketBlock)) {
				self.warn(line, format!("@keyframes {name} is malformed"));
				break;
			}

			let mut body: Vec<Declaration> = parser
				.parse_nested_block(|parser| Ok::<_, ParseError<()>>(self.parse_body(parser, None)))
				.unwrap_or_default();

			// キーフレームの中では、`!important` の付いた宣言は効かない。
			body.retain(|declaration| !declaration.important);

			let body: Rc<[Declaration]> = body.into();

			match positions {
				Ok(list) => frames.extend(list.into_iter().map(|at| (at, body.clone()))),
				Err(_) => self.warn(line, format!("Cannot read a position in @keyframes {name}")),
			}
		}

		crate::sort::by(&mut frames, |a, b| a.0.total_cmp(&b.0));
		Keyframes {
			name: name.into(),
			layer: scope.layer.clone(),
			frames,
		}
	}
}

/// `@layer` の `a.b` の形の名前を確かめ、注釈と前後の空白を除いて返す。
fn layer_name(text: &str) -> Option<String> {
	let mut input = Parser::new(text);
	let mut name = String::new();

	input.skip_whitespace();

	loop {
		match input.next_including_whitespace() {
			Ok(Token::Ident(part)) => name.push_str(part),
			_ => return None,
		}

		match input.next_including_whitespace() {
			Ok(Token::Delim('.')) => name.push('.'),
			Ok(Token::WhiteSpace(_)) => return input.is_exhausted().then_some(name),
			Err(_) => return Some(name),
			_ => return None,
		}
	}
}

/// 次が宣言でなく、入れ子のルールかを返す。読む位置は変えない。
///
/// `text:hover { … }` のように要素名で始まるルールは宣言と似ているので、`;` より先に波括弧が
/// あるかで見分ける。独自プロパティの値には、波括弧も書ける。
fn starts_rule(parser: &mut Parser<'_>) -> bool {
	let start = parser.state();
	let is_rule = match parser.next().cloned() {
		Ok(Token::Ident(name)) if name.starts_with("--") && parser.expect_colon().is_ok() => false,
		Ok(Token::Ident(_)) => loop {
			match parser.next() {
				Ok(Token::CurlyBracketBlock) => break true,
				Ok(Token::Semicolon) | Err(_) => break false,
				Ok(_) => {}
			}
		},
		_ => true,
	};

	parser.reset(&start);
	is_rule
}

/// `from`、`to`、割合を読む。
fn keyframe_position(parser: &mut Parser<'_>) -> Result<f32> {
	match parser.next()? {
		Token::Ident(word) if word.eq_ignore_ascii_case("from") => Ok(0.0),
		Token::Ident(word) if word.eq_ignore_ascii_case("to") => Ok(1.0),
		Token::Percentage { unit_value, .. } if (0.0..=1.0).contains(unit_value) => Ok(*unit_value),
		_ => Err(ParseError::unexpected_token()),
	}
}

/// 宣言の名前、値、`!important` を読む。
fn read_declaration(parser: &mut Parser<'_>) -> Result<Declaration> {
	let name = parser.expect_ident_cloned()?;

	parser.expect_colon()?;
	let custom = name.starts_with("--");
	let value = parser.parse_until_before(Delimiter::Bang, |parser| {
		read_tokens(parser).ok_or_else(ParseError::<()>::unexpected_token)
	})?;
	let important = parser.try_parse(cssparser::parse_important).is_ok();

	if !custom && value.is_empty() {
		return Err(ParseError::unexpected_token());
	}

	Ok(Declaration {
		name: match custom {
			true => (&*name).into(),
			false => name.to_ascii_lowercase().into(),
		},
		has_var: has_var(&value),
		value,
		important,
	})
}

/// `name: value` が使える宣言かを返す。
pub fn is_supported(declaration: &str) -> bool {
	let read = Parser::new(declaration).parse_entirely(read_declaration);

	read.is_ok_and(|declaration| check(&declaration) == Applied::Yes)
}

/// 宣言が使えるかを、仮のスタイルに反映して確かめる。
fn check(declaration: &Declaration) -> Applied {
	if declaration.name.starts_with("--") {
		return Applied::Yes;
	}

	// `content` はスタイルに持たず、`::before` と `::after` を作るときに読む。
	if &*declaration.name == "content" {
		return match declaration.has_var || content::is_valid(&declaration.value) {
			true => Applied::Yes,
			false => Applied::InvalidValue,
		};
	}

	let viewport = Viewport::new(1000.0, 1000.0, 1.0);
	let parent = Style::default();
	let cx = Context {
		units: Units {
			font_size: 16.0,
			root_font_size: 16.0,
			line_height: 19.2,
			root_line_height: 19.2,
			viewport: &viewport,
			query: Size::default(),
		},
		parent: &parent,
	};
	let result = apply(
		&mut Style::default(),
		&declaration.name,
		&declaration.value,
		&cx,
	);

	// 変数を含む値は、展開するまで正しいかわからない。
	match (result, declaration.has_var) {
		(Applied::InvalidValue, true) => Applied::Yes,
		(result, _) => result,
	}
}
