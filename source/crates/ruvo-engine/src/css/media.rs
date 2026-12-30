//! `@media` の条件。画面の状態が変わるたびに評価し直す。

use std::rc::Rc;

use ruvo_platform::{ColorScheme, Size, Viewport};

use super::apply::single;
use super::token::{Tok, Vars};
use super::value::Units;

/// 条件を調べるときの、画面とホストの状態。
#[derive(Clone, Copy)]
pub struct Facts<'a> {
	pub viewport: &'a Viewport,
	/// ホストの名前。
	pub host: &'a str,
	/// `style()` で調べる要素の変数。`@container` の外では `None`。
	pub vars: Option<&'a Vars>,
}

/// コンマで区切った条件。どれか1つを満たせば成り立つ。
#[derive(Debug, Clone, PartialEq)]
pub struct Media(Vec<Condition>);

/// 組み合わせた条件。
#[derive(Debug, Clone, PartialEq)]
enum Condition {
	/// 読めなかった条件。`not` を付けても成り立たない。
	Unknown,
	Feature(Feature),
	Not(Box<Condition>),
	/// すべて満たす必要がある。
	All(Vec<Condition>),
	/// どれか1つを満たせばよい。
	Any(Vec<Condition>),
}

#[derive(Debug, Clone, PartialEq)]
enum Feature {
	/// `screen` と `all`。
	Always,
	Never,
	Width(Compare, f32),
	Height(Compare, f32),
	Landscape(bool),
	Dark(bool),
	ReducedMotion(bool),
	HighContrast(bool),
	ReducedTransparency(bool),
	/// 幅を高さで割った比。
	Ratio(Compare, f32),
	/// 1 CSS ピクセルあたりの物理ピクセル。
	Resolution(Compare, f32),
	/// 指でなく、重ねて指せる装置(マウスなど)で操作するか。
	Hover(bool),
	Platform(PlatformQuery),
	/// 変数の値。値がなければ、宣言されているかだけを調べる。
	Style(Rc<str>, Option<Vec<Tok>>),
}

/// 大きさや比を左に置いた比べ方。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Compare {
	Less,
	AtMost,
	Equal,
	AtLeast,
	More,
}

impl Compare {
	/// 値の並びの先頭にある記号を読み、残りと一緒に返す。
	fn parse(tokens: &[Tok]) -> Option<(Self, &[Tok])> {
		Some(match tokens {
			[Tok::Delim('<'), Tok::Delim('='), rest @ ..] => (Self::AtMost, rest),
			[Tok::Delim('>'), Tok::Delim('='), rest @ ..] => (Self::AtLeast, rest),
			[Tok::Delim('<'), rest @ ..] => (Self::Less, rest),
			[Tok::Delim('>'), rest @ ..] => (Self::More, rest),
			[Tok::Delim('='), rest @ ..] => (Self::Equal, rest),
			_ => return None,
		})
	}

	/// 左右を入れ替えた比べ方を返す。
	fn flipped(self) -> Self {
		match self {
			Self::Less => Self::More,
			Self::AtMost => Self::AtLeast,
			Self::Equal => Self::Equal,
			Self::AtLeast => Self::AtMost,
			Self::More => Self::Less,
		}
	}

	/// 上限の向きかを返す。`=` は `None`。
	fn is_upper(self) -> Option<bool> {
		match self {
			Self::Less | Self::AtMost => Some(true),
			Self::Equal => None,
			Self::AtLeast | Self::More => Some(false),
		}
	}

	/// 画面の大きさが条件を満たすかを返す。
	fn matches(self, size: f32, value: f32) -> bool {
		match self {
			Self::Less => size < value,
			Self::AtMost => size <= value,
			Self::Equal => size == value,
			Self::AtLeast => size >= value,
			Self::More => size > value,
		}
	}
}

/// `(platform: ...)` で指定できる実行先。
#[derive(Debug, Clone, Copy, PartialEq)]
enum PlatformQuery {
	Ios,
	Android,
	Macos,
	Windows,
	Linux,
	Web,
	Headless,
	Mobile,
	Desktop,
	/// ブラウザ以外のすべて。`display-mode` の判定だけに使う。
	App,
}

impl PlatformQuery {
	/// 条件の値を読む。知らない名前は `None`。
	fn parse(word: &str) -> Option<Self> {
		Some(match &*word.to_ascii_lowercase() {
			"ios" => Self::Ios,
			"android" => Self::Android,
			"macos" => Self::Macos,
			"windows" => Self::Windows,
			"linux" => Self::Linux,
			"web" => Self::Web,
			"headless" => Self::Headless,
			"mobile" => Self::Mobile,
			"desktop" => Self::Desktop,
			_ => return None,
		})
	}

	/// ホストの名前がこの指定に当たるかを返す。
	fn matches(self, host: &str) -> bool {
		match self {
			Self::Ios => host == "ios",
			Self::Android => host == "android",
			Self::Macos => host == "macos",
			Self::Windows => host == "windows",
			Self::Linux => host == "linux",
			Self::Web => host == "web",
			Self::Headless => host == "headless",
			Self::Mobile => matches!(host, "ios" | "android"),
			Self::Desktop => matches!(host, "macos" | "windows" | "linux"),
			Self::App => host != "web",
		}
	}
}

impl Media {
	/// 条件を読む。読めない条件は `Unknown` として残す。
	pub fn parse(tokens: &[Tok]) -> Self {
		let queries = tokens.split(|token| *token == Tok::Comma);

		Self(queries.map(Condition::query).collect())
	}

	/// 読めなかった条件を含むかを返す。
	pub fn has_unknown(&self) -> bool {
		self.0
			.iter()
			.any(|query| query.any(&|condition| *condition == Condition::Unknown))
	}

	/// 読めなかった条件のために、画面がどう変わっても成り立たないかを返す。
	pub fn is_unknown(&self) -> bool {
		self.0.iter().all(Condition::is_unknown)
	}

	/// 幅と高さだけの条件かを返す。
	pub fn is_size_only(&self) -> bool {
		!self.has_unknown()
			&& !self.has_feature(|feature| {
				!matches!(
					feature,
					Feature::Width(..)
						| Feature::Height(..)
						| Feature::Ratio(..)
						| Feature::Landscape(_)
						| Feature::Style(..)
				)
			})
	}

	/// 高さがわからないと決まらない条件があるかを返す。
	pub fn needs_height(&self) -> bool {
		self.has_feature(|feature| !matches!(feature, Feature::Width(..) | Feature::Style(..)))
	}

	/// 大きさを調べる条件があるかを返す。
	pub fn needs_size(&self) -> bool {
		self.has_feature(|feature| !matches!(feature, Feature::Style(..)))
	}

	/// 変数を調べる条件があるかを返す。
	pub fn needs_style(&self) -> bool {
		self.has_feature(|feature| matches!(feature, Feature::Style(..)))
	}

	/// `found` に当たる条件が1つでもあるかを返す。
	fn has_feature(&self, found: fn(&Feature) -> bool) -> bool {
		self.0.iter().any(|query| {
			query.any(
				&|condition| matches!(condition, Condition::Feature(feature) if found(feature)),
			)
		})
	}

	/// 今の状態で成り立つかを返す。
	pub fn matches(&self, facts: Facts<'_>) -> bool {
		self.0
			.iter()
			.any(|query| query.evaluate(facts) == Some(true))
	}
}

impl Condition {
	/// `screen and (min-width: 600px)` のような、コンマの間の1つを読む。
	fn query(tokens: &[Tok]) -> Self {
		let (negated, rest) = match tokens {
			[word, rest @ ..] if word.is("not") => (true, rest),
			[word, rest @ ..] if word.is("only") => (false, rest),
			_ => (false, tokens),
		};
		let Some((Tok::Ident(kind), rest)) = rest.split_first() else {
			// 種類がなければ、全体が括弧の条件。
			return Self::parse(tokens);
		};
		let kind = match &*kind.to_ascii_lowercase() {
			"screen" | "all" => Feature::Always,
			"print" | "speech" => Feature::Never,
			_ => return Self::Unknown,
		};
		let mut parts = vec![Self::Feature(kind)];

		match rest {
			[] => {}
			[word, rest @ ..] if word.is("and") => parts.push(Self::parse(rest)),
			_ => return Self::Unknown,
		}

		match negated {
			true => Self::Not(Box::new(Self::All(parts))),
			false => Self::All(parts),
		}
	}

	/// `not A`、`A and B`、`A or B` を読む。`and` と `or` は混ぜられない。
	fn parse(tokens: &[Tok]) -> Self {
		Self::combine(tokens, Self::group)
	}

	/// `not`、`and`、`or` でつないだ条件を読む。`group` は、つなぐ条件の1つを読む。
	fn combine(tokens: &[Tok], group: fn(&Tok) -> Self) -> Self {
		if let [word, condition] = tokens
			&& word.is("not")
		{
			return Self::Not(Box::new(group(condition)));
		}

		let Some((first, rest)) = tokens.split_first() else {
			return Self::Unknown;
		};
		let mut parts = vec![group(first)];
		let is_any = rest.first().is_some_and(|word| word.is("or"));
		let joiner = if is_any { "or" } else { "and" };

		for pair in rest.chunks(2) {
			match pair {
				[word, condition] if word.is(joiner) => parts.push(group(condition)),
				_ => return Self::Unknown,
			}
		}

		match (parts.len(), is_any) {
			(1, _) => parts.remove(0),
			(_, true) => Self::Any(parts),
			(_, false) => Self::All(parts),
		}
	}

	/// 括弧で囲んだ条件を読む。
	fn group(token: &Tok) -> Self {
		let Tok::Func(name, args) = token else {
			return Self::Unknown;
		};

		match (name.is_empty(), args.first()) {
			(true, Some(Tok::Func(inner, _))) if inner.is_empty() => Self::parse(args),
			(true, Some(word)) if word.is("not") => Self::parse(args),
			(true, Some(_)) => Self::range(args)
				.or_else(|| Feature::parse(args).map(Self::Feature))
				.unwrap_or(Self::Unknown),
			(false, Some(_)) if &**name == "style" => Self::style(args),
			_ => Self::Unknown,
		}
	}

	/// `style(--名前: 値)` の中を読む。条件ごとに括弧で囲めば、`and` などでつなげる。
	fn style(tokens: &[Tok]) -> Self {
		let group = |token: &Tok| match token {
			Tok::Func(name, args) if name.is_empty() => Self::style(args),
			_ => Self::Unknown,
		};

		match tokens {
			[Tok::Ident(name), value @ ..] if name.starts_with("--") => {
				let value = (!value.is_empty()).then(|| value.to_vec());

				Self::Feature(Feature::Style(name.clone(), value))
			}
			tokens => Self::combine(tokens, group),
		}
	}

	/// `width >= 600px`、`600px <= width`、`400px < width < 600px` を読む。
	fn range(tokens: &[Tok]) -> Option<Self> {
		let sign = |tokens: &[Tok]| {
			tokens
				.iter()
				.position(|token| matches!(token, Tok::Delim('<' | '>' | '=')))
		};
		let (left, rest) = tokens.split_at(sign(tokens)?);
		let (first, rest) = Compare::parse(rest)?;
		let Some(end) = sign(rest) else {
			return Feature::compare(left, first, rest)
				.or_else(|| Feature::compare(rest, first.flipped(), left))
				.map(Self::Feature);
		};
		let (middle, rest) = rest.split_at(end);
		let (second, right) = Compare::parse(rest)?;

		// 2つの記号は同じ向きでなければならない。
		if first.is_upper()? != second.is_upper()? {
			return None;
		}

		Some(Self::All(vec![
			Self::Feature(Feature::compare(middle, first.flipped(), left)?),
			Self::Feature(Feature::compare(middle, second, right)?),
		]))
	}

	/// 自分か、含まれる条件のどれかが `found` に当たるかを返す。
	fn any(&self, found: &dyn Fn(&Self) -> bool) -> bool {
		found(self)
			|| match self {
				Self::Unknown | Self::Feature(_) => false,
				Self::Not(inner) => inner.any(found),
				Self::All(list) | Self::Any(list) => list.iter().any(|inner| inner.any(found)),
			}
	}

	/// 読めなかった条件のために、決して成り立たないかを返す。
	fn is_unknown(&self) -> bool {
		match self {
			Self::Unknown => true,
			Self::Feature(_) => false,
			Self::Not(inner) => inner.is_unknown(),
			Self::All(list) => list.iter().any(Self::is_unknown),
			Self::Any(list) => list.iter().all(Self::is_unknown),
		}
	}

	/// 成り立つかを返す。読めない条件のために決まらなければ `None`。
	fn evaluate(&self, facts: Facts<'_>) -> Option<bool> {
		// `decisive` が1つでもあれば決まり、なければ、決まらないものが残るかを見る。
		let combine = |list: &[Self], decisive: bool| {
			let mut result = Some(!decisive);

			for condition in list {
				match condition.evaluate(facts) {
					Some(value) if value == decisive => return Some(decisive),
					Some(_) => {}
					None => result = None,
				}
			}

			result
		};

		match self {
			Self::Unknown => None,
			Self::Feature(feature) => Some(feature.matches(facts)),
			Self::Not(inner) => inner.evaluate(facts).map(|value| !value),
			Self::All(list) => combine(list, false),
			Self::Any(list) => combine(list, true),
		}
	}
}

impl Feature {
	/// `名前: 値` を読む。`:` は字句にする前に空白へ置き換えてある。
	fn parse(tokens: &[Tok]) -> Option<Self> {
		let (name, rest) = tokens.split_first()?;
		let name = name.ident()?.to_ascii_lowercase();
		let word = |yes: &str, no: &str| match rest {
			[token] if token.is(yes) => Some(true),
			[token] if token.is(no) => Some(false),
			_ => None,
		};
		// どのホストでも結果が同じ条件。値のない書き方は、`none` などの「ない」値でないかを表す。
		let fixed = |current: &str, others: &[&str], plain: bool| match rest {
			[] => Some(Self::constant(plain)),
			[token] if token.is(current) => Some(Self::Always),
			[token] if others.iter().any(|other| token.is(other)) => Some(Self::Never),
			_ => None,
		};

		if let Some(base) = name.strip_prefix("min-") {
			return Self::measure(base, Compare::AtLeast, rest);
		}

		if let Some(base) = name.strip_prefix("max-") {
			return Self::measure(base, Compare::AtMost, rest);
		}

		if let Some(measured) = Self::measure(&name, Compare::Equal, rest) {
			return Some(measured);
		}

		Some(match &*name {
			// 値のない書き方は、0 でないかを表す。
			"width" | "inline-size" if rest.is_empty() => Self::Width(Compare::More, 0.0),
			"height" | "block-size" if rest.is_empty() => Self::Height(Compare::More, 0.0),
			"aspect-ratio" if rest.is_empty() => Self::Ratio(Compare::More, 0.0),
			"resolution" if rest.is_empty() => Self::Resolution(Compare::More, 0.0),
			"platform" => Self::Platform(PlatformQuery::parse(single(rest)?.ident()?)?),
			"orientation" if rest.is_empty() => Self::Always,
			"orientation" => Self::Landscape(word("landscape", "portrait")?),
			"prefers-color-scheme" if rest.is_empty() => Self::Always,
			"prefers-color-scheme" => Self::Dark(word("dark", "light")?),
			"prefers-reduced-motion" => {
				Self::ReducedMotion(rest.is_empty() || word("reduce", "no-preference")?)
			}
			"prefers-reduced-transparency" => {
				Self::ReducedTransparency(rest.is_empty() || word("reduce", "no-preference")?)
			}
			"prefers-contrast" => match rest {
				// OSの設定は上げるか標準かだけなので、下げる条件は成り立たない。
				[token] if token.is("less") || token.is("custom") => Self::Never,
				_ => Self::HighContrast(rest.is_empty() || word("more", "no-preference")?),
			},
			"hover" | "any-hover" => Self::Hover(rest.is_empty() || word("hover", "none")?),
			"pointer" | "any-pointer" => match rest {
				[] => Self::Always,
				[token] if token.is("none") => Self::Never,
				_ => Self::Hover(word("fine", "coarse")?),
			},
			// 描く色は sRGB の8ビットで、OS が色を置き換えることはない。
			"color-gamut" => fixed("srgb", &["p3", "rec2020"], true)?,
			"dynamic-range" | "video-dynamic-range" => fixed("standard", &["high"], true)?,
			"forced-colors" => fixed("none", &["active"], false)?,
			"inverted-colors" => fixed("none", &["inverted"], false)?,
			"prefers-reduced-data" => fixed("no-preference", &["reduce"], false)?,
			"scripting" => fixed("enabled", &["none", "initial-only"], true)?,
			"update" => fixed("fast", &["slow", "none"], true)?,
			"overflow-block" => fixed("scroll", &["none", "paged"], true)?,
			"overflow-inline" => fixed("scroll", &["none"], true)?,
			"scan" => fixed("progressive", &["interlace"], true)?,
			"display-mode" => match rest {
				[] => Self::Always,
				// ブラウザのタブで動くのは Web だけで、ほかは独立したアプリになる。
				[token] if token.is("browser") => Self::Platform(PlatformQuery::Web),
				[token] if token.is("standalone") => Self::Platform(PlatformQuery::App),
				[token] if token.is("fullscreen") || token.is("minimal-ui") => Self::Never,
				_ => return None,
			},
			_ => return None,
		})
	}

	/// 常に同じ結果の条件を作る。
	fn constant(value: bool) -> Self {
		if value { Self::Always } else { Self::Never }
	}

	/// 記号で比べる条件を読む。`name` は、大きさや比の名前1つ。
	fn compare(name: &[Tok], compare: Compare, value: &[Tok]) -> Option<Self> {
		Self::measure(&single(name)?.ident()?.to_ascii_lowercase(), compare, value)
	}

	/// 大きさ、比、解像度などを `value` と比べる条件を作る。
	fn measure(name: &str, compare: Compare, value: &[Tok]) -> Option<Self> {
		// 整数の条件は、どのホストでも同じ値になる。
		let count = |actual: f32| {
			let value = number(single(value)?)?;

			(value.fract() == 0.0).then(|| Self::constant(compare.matches(actual, value)))
		};

		match name {
			"width" | "inline-size" | "device-width" => {
				Some(Self::Width(compare, pixels(single(value)?)?))
			}
			"height" | "block-size" | "device-height" => {
				Some(Self::Height(compare, pixels(single(value)?)?))
			}
			"aspect-ratio" | "device-aspect-ratio" => Some(Self::Ratio(compare, ratio(value)?)),
			"resolution" => Some(Self::Resolution(compare, resolution(single(value)?)?)),
			"color" => match value {
				[] => Some(Self::Always),
				_ => count(8.0),
			},
			"color-index" | "monochrome" | "grid" => match value {
				[] => Some(Self::Never),
				_ => count(0.0),
			},
			_ => None,
		}
	}

	/// 今の状態で成り立つかを返す。
	fn matches(&self, facts: Facts<'_>) -> bool {
		let Facts { viewport, host, .. } = facts;

		match self {
			Self::Always => true,
			Self::Never => false,
			Self::Platform(query) => query.matches(host),
			Self::Width(compare, value) => compare.matches(viewport.width, *value),
			Self::Height(compare, value) => compare.matches(viewport.height, *value),
			// 割り算の誤差を避けるため、幅と、高さから求めた幅を比べる。
			Self::Ratio(compare, value) => {
				compare.matches(viewport.width, viewport.height * *value)
			}
			Self::Resolution(compare, value) => compare.matches(viewport.scale, *value),
			Self::Landscape(expected) => viewport.is_landscape() == *expected,
			Self::Dark(expected) => (viewport.color_scheme == ColorScheme::Dark) == *expected,
			Self::ReducedMotion(expected) => viewport.reduced_motion == *expected,
			Self::HighContrast(expected) => viewport.high_contrast == *expected,
			Self::ReducedTransparency(expected) => viewport.reduced_transparency == *expected,
			Self::Hover(expected) => {
				let is_touch = viewport.touch || PlatformQuery::Mobile.matches(host);

				is_touch != *expected
			}
			Self::Style(name, value) => {
				let own = facts.vars.and_then(|vars| vars.get(name));

				match value {
					Some(value) => own == Some(value),
					None => own.is_some(),
				}
			}
		}
	}
}

/// 条件の中の長さを読む。em と rem は、CSSの仕様どおり初期の文字の大きさを使う。
fn pixels(value: &Tok) -> Option<f32> {
	units(&Viewport::new(0.0, 0.0, 1.0)).pixels(value)
}

/// 条件の中の数を読む。
fn number(value: &Tok) -> Option<f32> {
	units(&Viewport::new(0.0, 0.0, 1.0)).number(value)
}

/// 画面に依存しない、条件の中の値の読み方を返す。
fn units(viewport: &Viewport) -> Units<'_> {
	Units {
		font_size: 16.0,
		root_font_size: 16.0,
		line_height: 19.2,
		root_line_height: 19.2,
		viewport,
		query: Size::default(),
	}
}

/// `16 / 9` か1つの数を、比にする。
fn ratio(value: &[Tok]) -> Option<f32> {
	let (width, height) = match value {
		[width] => (number(width)?, 1.0),
		[width, Tok::Delim('/'), height] => (number(width)?, number(height)?),
		_ => return None,
	};

	(width >= 0.0 && height >= 0.0 && (width > 0.0 || height > 0.0)).then_some(width / height)
}

/// 解像度を、1 CSS ピクセルあたりの物理ピクセルで読む。
fn resolution(value: &Tok) -> Option<f32> {
	match value {
		Tok::Dim(value, unit) => match &**unit {
			"dppx" | "x" => Some(*value),
			"dpi" => Some(value / 96.0),
			"dpcm" => Some(value * 2.54 / 96.0),
			_ => None,
		},
		token if token.is("infinite") => Some(f32::INFINITY),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::super::token::tokenize;
	use super::*;

	/// 条件が、横 800、縦 600、2倍の画面で成り立つかを返す。読めない条件は `None`。
	fn matches(condition: &str, host: &str) -> Option<bool> {
		let viewport = Viewport::new(800.0, 600.0, 2.0);
		let media = Media::parse(&tokenize(&condition.replace(':', " "))?);
		let facts = Facts {
			viewport: &viewport,
			host,
			vars: None,
		};

		(!media.has_unknown()).then(|| media.matches(facts))
	}

	/// 比、解像度、操作の装置などの条件を、書き方ごとに確認する。
	#[test]
	fn media_features_are_evaluated() {
		for (condition, expected) in [
			("(aspect-ratio: 4 / 3)", true),
			("(min-aspect-ratio: 3/2)", false),
			("(1 < aspect-ratio <= 4/3)", true),
			("(resolution: 2dppx)", true),
			("(min-resolution: 200dpi)", false),
			("(resolution >= 1.5x)", true),
			("(width)", true),
			("(color)", true),
			("(min-color: 8)", true),
			("(monochrome)", false),
			("(color-gamut: srgb)", true),
			("(color-gamut: p3)", false),
			("(forced-colors: none)", true),
			("(prefers-reduced-transparency)", false),
			("(display-mode: standalone)", true),
			("(scripting: enabled) and (update: fast)", true),
			("(min-width: calc(20em + 10px))", true),
		] {
			assert_eq!(matches(condition, "macos"), Some(expected), "{condition}");
		}

		assert_eq!(matches("(hover: hover)", "macos"), Some(true));
		assert_eq!(matches("(hover: hover)", "ios"), Some(false));
		assert_eq!(matches("(any-pointer: coarse)", "android"), Some(true));
		assert_eq!(matches("(hover: maybe)", "ios"), None);
		assert_eq!(matches("(1 < aspect-ratio > 2)", "ios"), None);
	}
}
