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
	/// `::placeholder` などの擬似要素。`::before` と `::after` は箱を作り、ほかの宣言は
	/// 対応する要素のプロパティに置き換える。
	pub pseudo: Option<PseudoElement>,
}

/// 対応している擬似要素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PseudoElement {
	Placeholder,
	Selection,
	Before,
	After,
}

impl PseudoElement {
	/// 中身を作る擬似要素なら、前か後かの番号を返す。
	pub fn generated(self) -> Option<usize> {
		match self {
			Self::Before => Some(0),
			Self::After => Some(1),
			Self::Placeholder | Self::Selection => None,
		}
	}
}

/// 属性の値の比べ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttributeOperator {
	Equals,
	Prefix,
	Suffix,
	Substring,
	Word,
	Dash,
}

impl AttributeOperator {
	/// 要素の値 `own` が、書いた値 `wanted` の条件を満たすかを返す。
	fn matches(self, own: &str, wanted: &str) -> bool {
		match self {
			Self::Equals => own == wanted,
			// 空の値を書いた部分一致は、何にも一致しない。
			Self::Prefix => !wanted.is_empty() && own.starts_with(wanted),
			Self::Suffix => !wanted.is_empty() && own.ends_with(wanted),
			Self::Substring => !wanted.is_empty() && own.contains(wanted),
			Self::Word => own.split_ascii_whitespace().any(|word| word == wanted),
			Self::Dash => own
				.strip_prefix(wanted)
				.is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
		}
	}
}

/// 祖先か兄弟の条件に使うクラス、属性と状態。ここにないものは、他の要素の照合に影響しない。
#[derive(Debug, Default)]
pub struct OuterNames {
	pub classes: HashSet<String>,
	pub attributes: HashSet<String>,
	pub states: HashSet<State>,
	/// マウスが要素や子孫に出入りしたとき、照合結果が変わりうる要素。
	pub hover: Targets,
	/// 要素や子孫を押したときと離したとき、照合結果が変わりうる要素。
	pub active: Targets,
}

/// 同じ複合セレクターに書かれた必須条件を1つだけ覚える。
#[derive(Debug, Default)]
pub struct Targets {
	all: bool,
	classes: HashSet<Rc<str>>,
	tags: HashSet<Rc<str>>,
}

impl Targets {
	/// 条件を絞れないセレクターが1つでもあれば、その状態ではすべてを対象にする。
	fn add(&mut self, compound: &Compound) {
		if self.all {
			return;
		}

		for simple in compound {
			if let Simple::Class(class) = simple {
				self.classes.insert(class.clone());
				return;
			}
		}

		for simple in compound {
			if let Simple::Tag(tag) = simple {
				self.tags.insert(tag.clone());
				return;
			}
		}

		self.all = true;
	}

	/// この状態に依存するセレクターが1つでもあれば真。
	pub fn any(&self) -> bool {
		self.all || !self.classes.is_empty() || !self.tags.is_empty()
	}

	/// どれかの条件に合う可能性があるかを返す。
	pub fn includes(&self, tag: &str, classes: &[Box<str>]) -> bool {
		self.all || self.tags.contains(tag) || classes.iter().any(|c| self.classes.contains(&**c))
	}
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
	/// 部分一致か、大文字と小文字を区別しない属性の条件。最後の値は区別しないか。
	AttributeMatch(Rc<str>, AttributeOperator, Rc<str>, bool),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
	/// 持つクラスを順に渡す。[`Self::has_class`] が真になるクラスを、漏れなく渡す。
	fn each_class(self, visit: &mut dyn FnMut(&str));
	/// 属性があり、`value` があれば値も一致するかを返す。
	fn has_attribute(self, name: &str, value: Option<&str>) -> bool;
	/// 属性の値を文字列で返す。部分一致と `attr()` で使う。
	fn attribute_text(self, _name: &str) -> Option<String> {
		None
	}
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

	/// `~` の左側に一致する兄弟が前にあるかを返す。照合中は同じ条件の結果を共有できる。
	fn any_previous(
		self,
		_selector: &Selector,
		_part: usize,
		matches: impl Fn(Self) -> bool,
	) -> bool {
		std::iter::successors(self.previous(), |element| element.previous()).any(matches)
	}
}

/// コンマ区切りの一覧を読む。`outer` は入れ子の外側のセレクター。
pub fn parse_list(
	parser: &mut Parser<'_>,
	outer: Option<&Rc<[Selector]>>,
) -> Result<Vec<Selector>> {
	parser.parse_comma_separated(|parser| parse_one(parser, outer))
}

/// `:not()` などの引数の一覧を読む。擬似要素は書けない。
fn parse_arguments(parser: &mut Parser<'_>) -> Result<Vec<Selector>> {
	let list = parse_list(parser, None)?;

	match list.iter().any(|selector| selector.pseudo.is_some()) {
		true => Err(ParseError::unexpected_token()),
		false => Ok(list),
	}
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

	let pseudo = loop {
		let mut compound = parse_compound(parser, outer, &mut uses_outer)?;

		let pseudo = parse_pseudo_element(parser)?;

		// `::placeholder` だけを書いた場合は、すべての要素が対象になる。
		if compound.is_empty() {
			if pseudo.is_none() {
				return Err(ParseError::unexpected_token());
			}

			compound.push(Simple::Any);
		}

		compounds.push(compound);

		// 擬似要素の後には、何も続けられない。
		if pseudo.is_some() {
			break pseudo;
		}

		match parse_combinator(parser)? {
			Some(combinator) => combinators.push(combinator),
			None => break None,
		}
	};

	if let (Some(outer), false) = (outer, uses_outer) {
		compounds.insert(0, vec![Simple::Is(outer.clone())]);
		combinators.insert(0, Combinator::Descendant);
	}

	combinators.push(Combinator::Subject);
	let specificity = compounds
		.iter()
		.flatten()
		.fold((0, 0, 0), |total, simple| add(total, simple.specificity()));
	let specificity = match pseudo {
		Some(_) => add(specificity, (0, 0, 1)),
		None => specificity,
	};
	let parts = combinators.into_iter().zip(compounds).rev().collect();

	Ok(Selector {
		parts,
		specificity,
		pseudo,
	})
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
			// `::` は擬似要素なので、呼び出し元で読む。
			Token::Colon if !starts_colon(parser) && !starts_legacy(parser) => {
				parse_pseudo_class(parser)?
			}
			_ => {
				parser.reset(&start);
				break;
			}
		});
	}

	Ok(compound)
}

/// 次の字が `:` かを、読み進めずに調べる。
fn starts_colon(parser: &mut Parser<'_>) -> bool {
	let start = parser.state();
	let found = matches!(parser.next_including_whitespace(), Ok(Token::Colon));

	parser.reset(&start);
	found
}

/// 次の字が、コロン1つで書いた古い書き方の `before` か `after` かを、読み進めずに調べる。
fn starts_legacy(parser: &mut Parser<'_>) -> bool {
	let start = parser.state();
	let found = matches!(
		parser.next_including_whitespace(),
		Ok(Token::Ident(name))
			if name.eq_ignore_ascii_case("before") || name.eq_ignore_ascii_case("after")
	);

	parser.reset(&start);
	found
}

/// `::before`、`::after`、`::placeholder`、`::selection` があれば読む。
/// `before` と `after` は、コロン1つでも書ける。
fn parse_pseudo_element(parser: &mut Parser<'_>) -> Result<Option<PseudoElement>> {
	let start = parser.state();

	if !matches!(parser.next_including_whitespace(), Ok(Token::Colon)) {
		parser.reset(&start);

		return Ok(None);
	}

	let doubled = starts_colon(parser);

	if doubled {
		parser.next_including_whitespace()?;
	} else if !starts_legacy(parser) {
		parser.reset(&start);

		return Ok(None);
	}

	let name = match parser.next_including_whitespace()? {
		Token::Ident(name) => name.to_ascii_lowercase(),
		_ => return Err(ParseError::unexpected_token()),
	};

	match &*name {
		"before" => Ok(Some(PseudoElement::Before)),
		"after" => Ok(Some(PseudoElement::After)),
		"placeholder" => Ok(Some(PseudoElement::Placeholder)),
		"selection" => Ok(Some(PseudoElement::Selection)),
		_ => Err(ParseError::unexpected_token()),
	}
}

/// `[name]`、`[name="value"]`、`^=` などの部分一致と、`i`、`s` の指定を読む。
fn parse_attribute(parser: &mut Parser<'_>) -> Result<Simple> {
	let name = parser.expect_ident_cloned()?;
	let start = parser.position();

	while parser.next().is_ok() {}

	let rest = parser.slice_from(start).trim();

	if rest.is_empty() {
		return Ok(Simple::Attribute((&*name).into(), None));
	}

	let operators = [
		("=", AttributeOperator::Equals),
		("^=", AttributeOperator::Prefix),
		("$=", AttributeOperator::Suffix),
		("*=", AttributeOperator::Substring),
		("~=", AttributeOperator::Word),
		("|=", AttributeOperator::Dash),
	];
	let found = operators
		.iter()
		.find_map(|(text, operator)| Some((*operator, rest.strip_prefix(text)?)));
	let Some((operator, rest)) = found else {
		return Err(ParseError::unexpected_token());
	};
	let mut input = Parser::new(rest);
	let value: Rc<str> = (&**input.expect_ident_or_string()?).into();
	let mut insensitive = false;

	if !input.is_exhausted() {
		insensitive = match &*input.expect_ident()?.to_ascii_lowercase() {
			"i" => true,
			"s" => false,
			_ => return Err(ParseError::unexpected_token()),
		};
	}

	if !input.is_exhausted() {
		return Err(ParseError::unexpected_token());
	}

	let name = (&*name).into();

	Ok(match (operator, insensitive) {
		(AttributeOperator::Equals, false) => Simple::Attribute(name, Some(value)),
		_ => Simple::AttributeMatch(name, operator, value, insensitive),
	})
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
				"not" => Ok(Simple::Not(parse_arguments(parser)?.into())),
				"is" => Ok(Simple::Is(parse_arguments(parser)?.into())),
				"where" => Ok(Simple::Where(parse_arguments(parser)?.into())),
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
			Self::AttributeMatch(name, operator, wanted, insensitive) => element
				.attribute_text(name)
				.is_some_and(|own| match insensitive {
					true => {
						operator.matches(&own.to_ascii_lowercase(), &wanted.to_ascii_lowercase())
					}
					false => operator.matches(&own, wanted),
				}),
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
	/// 一番右の要素が必ず持つクラス。条件になければ `None`。
	pub fn subject_class(&self) -> Option<&Rc<str>> {
		self.parts[0].1.iter().find_map(|simple| match simple {
			Simple::Class(class) => Some(class),
			_ => None,
		})
	}

	/// 要素に一致するかを返す。
	pub fn matches<E: Element>(&self, element: E) -> bool {
		self.match_rest(0, element)
	}

	/// 一番右は要素自身、それ以降は結合子に応じて祖先か兄弟に残りの条件を照合する。
	fn match_rest<E: Element>(&self, part: usize, element: E) -> bool {
		let Some((combinator, compound)) = self.parts.get(part) else {
			return true;
		};
		let matches = |current: E| {
			compound.iter().all(|simple| simple.matches(current))
				&& self.match_rest(part + 1, current)
		};

		match combinator {
			Combinator::Descendant => {
				std::iter::successors(element.parent(), |parent| parent.parent()).any(matches)
			}
			Combinator::Child => element.parent().is_some_and(matches),
			Combinator::NextSibling => element.previous().is_some_and(matches),
			Combinator::LaterSibling => element.any_previous(self, part, matches),
			Combinator::Subject => matches(element),
		}
	}

	/// 一番右ではない要素の条件に使う名前と状態を集める。`outer` は、全体が祖先か兄弟の条件のとき。
	pub fn collect_outer(&self, outer: bool, found: &mut OuterNames) {
		for (index, (_, compound)) in self.parts.iter().enumerate() {
			let outer = outer || index > 0;

			for simple in compound {
				match simple {
					Simple::State(state) => {
						match state {
							State::Hover => found.hover.add(compound),
							State::Active => found.active.add(compound),
							_ => {}
						}

						if outer {
							found.states.insert(*state);
						}
					}
					Simple::Class(class) if outer => {
						found.classes.insert(class.to_string());
					}
					Simple::Attribute(name, _) | Simple::AttributeMatch(name, ..) if outer => {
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
