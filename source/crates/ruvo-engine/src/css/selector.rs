//! セレクターの解析と照合。照合は一番右の要素から左へ進める。

use std::collections::HashSet;
use std::rc::Rc;

use cssparser::{ParseError, Parser, Token};
use ruvo_platform::Size;

type Result<T> = std::result::Result<T, ParseError<()>>;

/// 1つのセレクター。
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
	/// 右から左の順。結合子は、1つ右の要素との関係を表す。
	parts: Vec<(Combinator, Compound)>,
	pub specificity: Specificity,
}

/// 祖先か兄弟の条件に使うクラスと属性の名前。ここにない名前は、変わっても他の要素に影響しない。
#[derive(Debug, Default)]
pub struct OuterNames {
	pub classes: HashSet<String>,
	pub attributes: HashSet<String>,
}

/// id、クラス、タグの数。左から順に比べる。
pub type Specificity = (u16, u16, u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Combinator {
	/// 一番右の要素。
	Subject,
	Descendant,
	Child,
	NextSibling,
	LaterSibling,
}

/// 1つの要素への条件。すべてを満たせば一致する。
type Compound = Vec<Simple>;

#[derive(Debug, Clone, PartialEq)]
enum Simple {
	Tag(Rc<str>),
	Id(Rc<str>),
	Class(Rc<str>),
	Attribute(Rc<str>, Option<Rc<str>>),
	State(State),
	Root,
	/// `:nth-child(an+b)` の a と b。最後の値は後ろから数えるか。
	Nth(i32, i32, bool),
	Is(Rc<[Selector]>),
	/// :is() と同じ判定を行うが、引数に関係なく詳細度は 0。
	Where(Rc<[Selector]>),
	Not(Rc<[Selector]>),
	Any,
}

/// 操作によって変わる状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
	Hover,
	Active,
	Focus,
	FocusVisible,
	FocusWithin,
	Disabled,
	Checked,
}

/// 照合に必要な要素の情報。
pub trait Element: Copy {
	/// タグ名が一致するかを返す。
	fn is_tag(self, tag: &str) -> bool;
	/// `id` 属性が一致するかを返す。
	fn has_id(self, id: &str) -> bool;
	/// クラスを持つかを返す。
	fn has_class(self, class: &str) -> bool;
	/// 属性があり、`value` があれば値も一致するかを返す。
	fn has_attribute(self, name: &str, value: Option<&str>) -> bool;
	/// 一番近いコンテナの中身の大きさを返す。`needs_height` なら高さも分かるものだけを探す。
	fn container(self, _name: Option<&str>, _needs_height: bool) -> Option<Size> {
		None
	}
	/// 状態にあるかを返す。
	fn is_state(self, state: State) -> bool;
	/// 親の要素を返す。
	fn parent(self) -> Option<Self>;
	/// 1つ前の兄弟の要素を返す。
	fn previous(self) -> Option<Self>;
	/// 兄弟の中で、前と後ろにある要素の数を返す。
	fn siblings(self) -> (usize, usize);
}

/// コンマ区切りの一覧を読む。`outer` は入れ子の外側のセレクター。
pub fn parse_list(
	parser: &mut Parser<'_>,
	outer: Option<&Rc<[Selector]>>,
) -> Result<Vec<Selector>> {
	parser.parse_comma_separated(|parser| parse_one(parser, outer))
}

/// 1つのセレクターを読む。
fn parse_one(parser: &mut Parser<'_>, outer: Option<&Rc<[Selector]>>) -> Result<Selector> {
	parser.skip_whitespace();
	// 左から読み、最後に逆順にする。結合子は左隣との関係。
	let mut compounds: Vec<Compound> = Vec::new();
	let mut combinators: Vec<Combinator> = Vec::new();
	let mut uses_outer = false;
	let leading = parser.try_parse(parse_combinator_symbol).ok();

	if let (Some(combinator), Some(outer)) = (leading, outer) {
		compounds.push(vec![Simple::Is(outer.clone())]);
		combinators.push(combinator);
		uses_outer = true;
	} else if leading.is_some() {
		return Err(ParseError::unexpected_token());
	}

	loop {
		compounds.push(parse_compound(parser, outer, &mut uses_outer)?);

		match parse_combinator(parser)? {
			Some(combinator) => combinators.push(combinator),
			None => break,
		}
	}

	if let (Some(outer), false) = (outer, uses_outer) {
		compounds.insert(0, vec![Simple::Is(outer.clone())]);
		combinators.insert(0, Combinator::Descendant);
	}

	combinators.push(Combinator::Subject);
	let specificity = compounds
		.iter()
		.flatten()
		.fold((0, 0, 0), |total, simple| add(total, simple.specificity()));
	let parts = combinators.into_iter().zip(compounds).rev().collect();

	Ok(Selector { parts, specificity })
}

/// `>`、`+`、`~` と、その後の空白を読む。
fn parse_combinator_symbol(parser: &mut Parser<'_>) -> Result<Combinator> {
	let combinator = match parser.next()? {
		Token::Delim('>') => Combinator::Child,
		Token::Delim('+') => Combinator::NextSibling,
		Token::Delim('~') => Combinator::LaterSibling,
		_ => return Err(ParseError::unexpected_token()),
	};

	parser.skip_whitespace();
	Ok(combinator)
}

/// 次の要素との結合子を読む。セレクターが終わったら `None`。
fn parse_combinator(parser: &mut Parser<'_>) -> Result<Option<Combinator>> {
	let start = parser.state();
	let spaced = matches!(parser.next_including_whitespace(), Ok(Token::WhiteSpace(_)));

	parser.reset(&start);

	if let Ok(symbol) = parser.try_parse(parse_combinator_symbol) {
		return Ok(Some(symbol));
	}

	if parser.is_exhausted() {
		return Ok(None);
	}

	match spaced {
		true => {
			parser.skip_whitespace();
			Ok(Some(Combinator::Descendant))
		}
		false => Err(ParseError::unexpected_token()),
	}
}

/// 空白を挟まない条件の並びを読む。
fn parse_compound(
	parser: &mut Parser<'_>,
	outer: Option<&Rc<[Selector]>>,
	uses_outer: &mut bool,
) -> Result<Compound> {
	let mut compound = Vec::new();

	let mut outers = 0;

	loop {
		let start = parser.state();
		let token = match parser.next_including_whitespace() {
			Ok(token) => token.clone(),
			Err(_) => break,
		};

		compound.push(match token {
			// `&view` のように、入れ子の外側の要素に要素名の条件を足せる。
			Token::Ident(tag) if compound.len() == outers => Simple::Tag((&*tag).into()),
			Token::Delim('*') if compound.len() == outers => Simple::Any,
			Token::Delim('&') => {
				*uses_outer = true;
				outers += 1;

				match outer {
					Some(outer) => Simple::Is(outer.clone()),
					None => Simple::Root,
				}
			}
			Token::IDHash(id) => Simple::Id((&*id).into()),
			Token::Delim('.') => match parser.next_including_whitespace()? {
				Token::Ident(class) => Simple::Class((&**class).into()),
				_ => return Err(ParseError::unexpected_token()),
			},
			Token::SquareBracketBlock => parser.parse_nested_block(parse_attribute)?,
			Token::Colon => parse_pseudo_class(parser)?,
			_ => {
				parser.reset(&start);
				break;
			}
		});
	}

	match compound.is_empty() {
		true => Err(ParseError::unexpected_token()),
		false => Ok(compound),
	}
}

/// `[name]` と `[name="value"]` を読む。
fn parse_attribute(parser: &mut Parser<'_>) -> Result<Simple> {
	let name = parser.expect_ident_cloned()?;

	if parser.is_exhausted() {
		return Ok(Simple::Attribute((&*name).into(), None));
	}

	parser.expect_delim('=')?;
	let value = parser.expect_ident_or_string()?;

	Ok(Simple::Attribute((&*name).into(), Some((&**value).into())))
}

/// コロンの後の擬似クラスを読む。
fn parse_pseudo_class(parser: &mut Parser<'_>) -> Result<Simple> {
	let token = parser.next_including_whitespace()?.clone();

	Ok(match token {
		Token::Ident(name) => match &*name.to_ascii_lowercase() {
			"hover" => Simple::State(State::Hover),
			"active" => Simple::State(State::Active),
			"focus" => Simple::State(State::Focus),
			"focus-visible" => Simple::State(State::FocusVisible),
			"focus-within" => Simple::State(State::FocusWithin),
			"disabled" => Simple::State(State::Disabled),
			"checked" => Simple::State(State::Checked),
			"root" => Simple::Root,
			"first-child" => Simple::Nth(0, 1, false),
			"last-child" => Simple::Nth(0, 1, true),
			_ => return Err(ParseError::unexpected_token()),
		},
		Token::Function(name) => {
			let name = name.to_ascii_lowercase();

			parser.parse_nested_block(|parser| match &*name {
				"nth-child" | "nth-last-child" => {
					let (a, b) = cssparser::parse_nth(parser)?;

					Ok(Simple::Nth(a, b, name == "nth-last-child"))
				}
				"not" => Ok(Simple::Not(parse_list(parser, None)?.into())),
				"is" => Ok(Simple::Is(parse_list(parser, None)?.into())),
				"where" => Ok(Simple::Where(parse_list(parser, None)?.into())),
				_ => Err(ParseError::unexpected_token()),
			})?
		}
		_ => return Err(ParseError::unexpected_token()),
	})
}

/// 詳細度を足す。
fn add(a: Specificity, b: Specificity) -> Specificity {
	(a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

impl Simple {
	/// 条件1つの詳細度を返す。
	fn specificity(&self) -> Specificity {
		match self {
			Self::Id(_) => (1, 0, 0),
			Self::Tag(_) => (0, 0, 1),
			Self::Any | Self::Where(_) => (0, 0, 0),
			Self::Is(list) | Self::Not(list) => list
				.iter()
				.map(|selector| selector.specificity)
				.max()
				.unwrap_or_default(),
			_ => (0, 1, 0),
		}
	}

	/// 要素が条件を満たすかを返す。
	fn matches<E: Element>(&self, element: E) -> bool {
		match self {
			Self::Tag(tag) => element.is_tag(tag),
			Self::Id(id) => element.has_id(id),
			Self::Class(class) => element.has_class(class),
			Self::Attribute(name, value) => element.has_attribute(name, value.as_deref()),
			Self::State(state) => element.is_state(*state),
			Self::Root => element.parent().is_none(),
			Self::Nth(a, b, from_end) => {
				let (before, after) = element.siblings();
				let index = 1 + if *from_end { after } else { before } as i32;

				match *a {
					0 => index == *b,
					a => (index - b) % a == 0 && (index - b) / a >= 0,
				}
			}
			Self::Is(list) | Self::Where(list) => {
				list.iter().any(|selector| selector.matches(element))
			}
			Self::Not(list) => !list.iter().any(|selector| selector.matches(element)),
			Self::Any => true,
		}
	}
}

impl Selector {
	/// 要素に一致するかを返す。
	pub fn matches<E: Element>(&self, element: E) -> bool {
		let all = |compound: &Compound, element: E| compound.iter().all(|s| s.matches(element));

		all(&self.parts[0].1, element) && Self::match_rest(&self.parts[1..], element)
	}

	/// 残りの部分が、一致済みの `element` の祖先か兄弟に一致するかを返す。
	fn match_rest<E: Element>(parts: &[(Combinator, Compound)], element: E) -> bool {
		let Some(((combinator, compound), rest)) = parts.split_first() else {
			return true;
		};
		let step = |element: E| match combinator {
			Combinator::Descendant | Combinator::Child => element.parent(),
			_ => element.previous(),
		};
		let once = matches!(combinator, Combinator::Child | Combinator::NextSibling);
		let mut candidate = step(element);

		while let Some(current) = candidate {
			if compound.iter().all(|simple| simple.matches(current))
				&& Self::match_rest(rest, current)
			{
				return true;
			}

			candidate = if once { None } else { step(current) };
		}

		false
	}

	/// 一番右ではない要素の条件に使う名前を集める。`outer` は、全体が祖先か兄弟の条件のとき。
	pub fn collect_outer(&self, outer: bool, found: &mut OuterNames) {
		for (index, (_, compound)) in self.parts.iter().enumerate() {
			let outer = outer || index > 0;

			for simple in compound {
				match simple {
					Simple::Class(class) if outer => {
						found.classes.insert(class.to_string());
					}
					Simple::Attribute(name, _) if outer => {
						found.attributes.insert(name.to_string());
					}
					Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => {
						for selector in list.iter() {
							selector.collect_outer(outer, found);
						}
					}
					_ => {}
				}
			}
		}
	}

	/// 兄弟の増減で結果が変わりうるかを返す。
	pub fn depends_on_siblings(&self) -> bool {
		self.parts.iter().any(|(combinator, compound)| {
			matches!(
				combinator,
				Combinator::NextSibling | Combinator::LaterSibling
			) || compound.iter().any(|simple| match simple {
				Simple::Nth(..) => true,
				Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => {
					list.iter().any(Self::depends_on_siblings)
				}
				_ => false,
			})
		})
	}
}
