//! `@container` の条件。祖先の大きさを、画面の大きさの代わりにして `@media` と同じように調べる。

use ruvo_platform::{Size, Viewport};

use super::media::{Facts, Media};
use super::selector::Element;
use super::token::{Vars, tokenize};

/// 1つの `@container` の条件。
#[derive(Debug, Clone, PartialEq)]
pub struct Container {
	/// 調べる相手の名前。`None` は一番近いコンテナ。
	name: Option<String>,
	condition: Media,
}

impl Container {
	/// `名前 (min-width: 400px)` を読む。大きさ以外の条件があれば `None`。
	pub fn parse(prelude: &str) -> Option<Self> {
		// `:` は字句に含めないので、読む前に空白へ置き換える。
		let tokens = tokenize(&prelude.replace(':', " "))?;
		let name = (tokens.first().and_then(|token| token.ident()))
			.filter(|word| !word.eq_ignore_ascii_case("not"))
			.map(str::to_owned);
		let condition = Media::parse(&tokens[usize::from(name.is_some())..]);

		// 変数は子に継承するので、親の値を調べる。名前のある祖先の値は、途中で変わっていることがある。
		if name.is_some() && condition.needs_style() {
			return None;
		}

		condition.is_size_only().then_some(Self { name, condition })
	}

	/// 要素の祖先のコンテナが、条件を満たすかを返す。コンテナがなければ成り立たない。
	/// `vars` は親の変数。
	pub fn matches<E: Element>(&self, element: E, viewport: &Viewport, vars: &Vars) -> bool {
		let facts = |viewport| Facts {
			viewport,
			host: "",
			vars: Some(vars),
		};

		// どの要素も、変数を調べるコンテナになる。
		if !self.condition.needs_size() {
			return self.condition.matches(facts(viewport));
		}

		let needs_height = self.condition.needs_height();
		let Some(Size { width, height }) = element.container(self.name.as_deref(), needs_height)
		else {
			return false;
		};
		let mut size = *viewport;

		(size.width, size.height) = (width, height);
		self.condition.matches(facts(&size))
	}
}
