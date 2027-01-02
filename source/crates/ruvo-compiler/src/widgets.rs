//! ソースに書かれた `<WidgetElement>` から、ビルドのときに OS へ登録するウィジェットの一覧を作る。
//!
//! 種類の一覧は、アプリを動かす前に OS へ渡す必要がある。そのため名前などは固定の文字列に限り、
//! 読み取れない書き方は、実行時に気付くのではなく変換のときに知らせる。

use std::collections::HashSet;

use oxc::ast::ast::{
	Expression, ImportDeclarationSpecifier, JSXAttributeItem, JSXAttributeName, JSXAttributeValue,
	JSXElement, JSXElementName, JSXOpeningElement, Program, Statement,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{Scoping, SymbolId};
use oxc::span::GetSpan;
use serde::{Deserialize, Serialize};

use crate::module::name_of;

/// `WidgetElement` を公開する SDK のモジュール。
const MODULE: &str = "ruvo/widgets";
/// `<WidgetElement>` を囲んでもよい SDK の部品。画面に要素を作らない。
const TRANSPARENT: [&str; 3] = ["Fragment", "Suspense", "ErrorBoundary"];
const FIXED: &str = "Write name, title and size of <WidgetElement> as plain strings. They are registered with the OS at build time";
const REQUIRED: &str = "<WidgetElement> needs both name and title";
const SIZE: &str = "size of <WidgetElement> must be small, medium or large";
const NESTED: &str = "Write <WidgetElement> at the top level, outside View and other elements";

/// `<WidgetElement>` 1つ分。名前と題名の文字の検査は、設定ファイルのものと合わせて CLI が行う。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetDefinition {
	pub name: String,
	/// Apple の登録名。保存するデータの名前は変えない。
	#[serde(default)]
	pub kind: Option<String>,
	pub title: String,
	/// `small`、`medium`、`large` のどれか。省略時は None。
	pub size: Option<String>,
}

/// 集めた定義と、誤りの位置と説明。
#[derive(Default)]
pub(crate) struct Found {
	pub widgets: Vec<WidgetDefinition>,
	pub errors: Vec<(usize, &'static str)>,
}

/// JSX を関数の呼び出しに直す前のソースから集める。`WidgetElement` の import がなければ何も調べない。
pub(crate) fn find(program: &Program<'_>, scoping: &Scoping) -> Found {
	let mut visitor = Elements {
		widgets: HashSet::new(),
		hosts: HashSet::new(),
		scoping,
		depth: 0,
		found: Found::default(),
	};

	for statement in &program.body {
		let Statement::ImportDeclaration(import) = statement else {
			continue;
		};
		let source = import.source.value.as_str().unwrap_or_default();

		if source != "ruvo" && !source.starts_with("ruvo/") {
			continue;
		}

		for specifier in import.specifiers.iter().flatten() {
			let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier else {
				continue;
			};
			let Some(id) = named.local.symbol_id.get() else {
				continue;
			};
			let name = name_of(&named.imported);

			if source == MODULE && name == "WidgetElement" {
				visitor.widgets.insert(id);
			}

			if !TRANSPARENT.contains(&name.as_str()) {
				visitor.hosts.insert(id);
			}
		}
	}

	if !visitor.widgets.is_empty() {
		visitor.visit_program(program);
	}

	visitor.found
}

struct Elements<'s> {
	/// `WidgetElement` を取り込んだ束縛。
	widgets: HashSet<SymbolId>,
	/// 画面に要素を作る SDK の部品の束縛。`WidgetElement` も含める。
	hosts: HashSet<SymbolId>,
	scoping: &'s Scoping,
	/// 囲んでいる、画面の要素の数。
	depth: usize,
	found: Found,
}

impl Elements<'_> {
	/// 要素の名前が指す束縛。
	fn symbol(&self, name: &JSXElementName<'_>) -> Option<SymbolId> {
		let JSXElementName::IdentifierReference(tag) = name else {
			return None;
		};

		self.scoping
			.get_reference(tag.reference_id.get()?)
			.symbol_id()
	}

	/// 属性を読む。固定の文字列でなければ、値の位置に誤りを残す。
	fn define(&mut self, opening: &JSXOpeningElement<'_>) {
		let mut values = [None, None, None, None];

		for item in &opening.attributes {
			let JSXAttributeItem::Attribute(attribute) = item else {
				// `{...props}` の中身は、実行するまで分からない。
				self.fail(item.span().start, FIXED);
				return;
			};
			let JSXAttributeName::Identifier(name) = &attribute.name else {
				continue;
			};
			let index = match name.name.as_str() {
				"name" => 0,
				"title" => 1,
				"size" => 2,
				"kind" => 3,
				_ => continue,
			};

			let Some(text) = attribute.value.as_ref().and_then(fixed) else {
				self.fail(
					attribute.span.start,
					if index == 3 {
						"Write kind of <WidgetElement> as a plain string"
					} else {
						FIXED
					},
				);
				return;
			};

			if index == 2 && !matches!(text.as_str(), "small" | "medium" | "large") {
				self.fail(attribute.span.start, SIZE);
				return;
			}

			values[index] = Some(text);
		}

		let [Some(name), Some(title), size, kind] = values else {
			self.fail(opening.span.start, REQUIRED);
			return;
		};

		self.found.widgets.push(WidgetDefinition {
			name,
			title,
			size,
			kind,
		});
	}

	/// 誤りを1つ残す。
	fn fail(&mut self, offset: u32, message: &'static str) {
		self.found.errors.push((offset as usize, message));
	}
}

impl<'a> Visit<'a> for Elements<'_> {
	/// 画面の要素に囲まれているかを数えながら、中の要素を調べる。
	fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
		let name = &element.opening_element.name;
		let symbol = self.symbol(name);
		let host = matches!(name, JSXElementName::Identifier(_))
			|| symbol.is_some_and(|id| self.hosts.contains(&id));

		if symbol.is_some_and(|id| self.widgets.contains(&id)) {
			if self.depth > 0 {
				self.fail(element.span.start, NESTED);
			} else {
				self.define(&element.opening_element);
			}
		}

		self.depth += usize::from(host);
		walk::walk_jsx_element(self, element);
		self.depth -= usize::from(host);
	}
}

/// 固定の文字列を取り出す。JSX の文字参照は、そのままの文字として扱わず断る。
fn fixed(value: &JSXAttributeValue<'_>) -> Option<String> {
	match value {
		JSXAttributeValue::StringLiteral(text) => {
			let text = text.value.as_str()?;

			(!text
				.split_once('&')
				.is_some_and(|(_, rest)| rest.contains(';')))
			.then(|| text.to_string())
		}
		JSXAttributeValue::ExpressionContainer(container) => {
			match container.expression.as_expression()?.get_inner_expression() {
				Expression::StringLiteral(text) => text.value.as_str().map(str::to_string),
				Expression::TemplateLiteral(text) => {
					text.single_quasi()?.as_str().map(str::to_string)
				}
				_ => None,
			}
		}
		_ => None,
	}
}
