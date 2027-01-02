//! JSX の構文と束縛から、記述が固定の組み込み要素と実行時に決まる要素を数える。

use std::collections::{BTreeMap, HashMap};

use oxc::ast::ast::{
	ConditionalExpression, IfStatement, ImportDeclarationSpecifier, ImportOrExportKind,
	JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement, JSXExpression,
	LogicalExpression, Program, Statement,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{Scoping, SymbolId};
use serde::Serialize;

use crate::keys::Marked;
use crate::module::name_of;

mod components;
use components::Binding;
pub use components::{Component, ComponentUse};

pub(crate) struct Analysis {
	pub counts: UiCounts,
	pub components: Vec<ComponentUse>,
}

/// 到達した JSX / TSX 内の要素数。実行時の繰り返し回数は含まない。
pub type UiReport = BTreeMap<String, UiCounts>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiCounts {
	pub static_elements: usize,
	pub dynamic_elements: usize,
	/// 固定要素のうち子要素を持たず、空か単一のテキストを持つもの。
	pub static_leaves: usize,
}

/// 別名も認識し、同名の引数やユーザー定義コンポーネントとは束縛の ID で区別する。
pub(crate) fn count(
	program: &Program<'_>,
	scoping: &Scoping,
	source: Option<(&Marked, &str)>,
) -> Analysis {
	let mut bindings = HashMap::new();

	for statement in &program.body {
		let Statement::ImportDeclaration(import) = statement else {
			continue;
		};
		let Some(module) = import.source.value.as_str() else {
			continue;
		};

		if import.import_kind == ImportOrExportKind::Type
			|| !(module == "ruvo" || module.starts_with("ruvo/"))
		{
			continue;
		}

		for specifier in import.specifiers.iter().flatten() {
			match specifier {
				ImportDeclarationSpecifier::ImportSpecifier(named)
					if named.import_kind == ImportOrExportKind::Value
						&& let Some(id) = named.local.symbol_id.get() =>
				{
					let name = name_of(&named.imported);

					if matches!(module, "ruvo" | "ruvo/core")
						&& matches!(name.as_str(), "View" | "Text" | "Button" | "Image")
					{
						bindings.insert(id, Binding::Host);
					} else if source.is_some()
						&& let Some(kind) = components::component(module, &name)
					{
						bindings.insert(id, Binding::Named(kind));
					}
				}
				ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace)
					if source.is_some()
						&& let Some(id) = namespace.local.symbol_id.get() =>
				{
					bindings.insert(id, Binding::Namespace(module.to_owned()));
				}
				_ => {}
			}
		}
	}

	let mut visitor = Elements {
		bindings,
		scoping,
		counts: UiCounts::default(),
		uses: Vec::new(),
		conditional: false,
	};

	visitor.visit_program(program);
	Analysis {
		counts: visitor.counts,
		components: source.map_or_else(Vec::new, |(marked, text)| {
			components::locate(visitor.uses, marked, text)
		}),
	}
}

struct Elements<'s> {
	bindings: HashMap<SymbolId, Binding>,
	uses: Vec<(usize, Component)>,
	conditional: bool,
	scoping: &'s Scoping,
	counts: UiCounts,
}

impl Elements<'_> {
	/// OS 判定などで表示を切り替える条件分岐の内側では、代替表示がないと断定しない。
	fn in_branch(&mut self, visit: impl FnOnce(&mut Self)) {
		let previous = std::mem::replace(&mut self.conditional, true);

		visit(self);
		self.conditional = previous;
	}
}

impl<'a> Visit<'a> for Elements<'_> {
	/// if の中で使い分ける場合。
	fn visit_if_statement(&mut self, statement: &IfStatement<'a>) {
		self.in_branch(|visitor| walk::walk_if_statement(visitor, statement));
	}

	/// 三項演算子の中で使い分ける場合。
	fn visit_conditional_expression(&mut self, expression: &ConditionalExpression<'a>) {
		self.in_branch(|visitor| walk::walk_conditional_expression(visitor, expression));
	}

	/// 短絡評価で表示を切り替える場合。
	fn visit_logical_expression(&mut self, expression: &LogicalExpression<'a>) {
		self.in_branch(|visitor| walk::walk_logical_expression(visitor, expression));
	}

	/// 子を先に一度だけ調べる。動的な子孫があれば親も固定扱いしない。
	fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
		let previous = self.counts;
		let opening = &element.opening_element;
		let host = self.inspect(opening);

		walk::walk_jsx_element(self, element);

		if previous.dynamic_elements != self.counts.dynamic_elements
			|| !host
			|| !opening.attributes.iter().all(fixed_attribute)
			|| !element.children.iter().all(fixed_child)
		{
			self.counts.dynamic_elements += 1;
			return;
		}

		if previous.static_elements == self.counts.static_elements && element.children.len() <= 1 {
			self.counts.static_leaves += 1;
		}

		self.counts.static_elements += 1;
	}
}

/// 呼び出し、変数、オブジェクトを実行して判定することはしない。
fn literal(expression: &JSXExpression<'_>) -> bool {
	matches!(
		expression,
		JSXExpression::StringLiteral(_)
			| JSXExpression::NumericLiteral(_)
			| JSXExpression::BooleanLiteral(_)
			| JSXExpression::NullLiteral(_)
			| JSXExpression::EmptyExpression(_)
	)
}

/// 属性の展開、イベント、外部の式がある場合は通常の評価が必要になる。
fn fixed_attribute(item: &JSXAttributeItem<'_>) -> bool {
	let JSXAttributeItem::Attribute(attribute) = item else {
		return false;
	};
	let JSXAttributeName::Identifier(name) = &attribute.name else {
		return false;
	};

	if name.name.starts_with("on") {
		return false;
	}

	match &attribute.value {
		None | Some(JSXAttributeValue::StringLiteral(_)) => true,
		Some(JSXAttributeValue::ExpressionContainer(value)) => literal(&value.expression),
		_ => false,
	}
}

/// 通常の子要素は既に訪問した集計を使い、展開やフラグメントは保守的に扱う。
fn fixed_child(child: &JSXChild<'_>) -> bool {
	match child {
		JSXChild::Text(_) | JSXChild::Element(_) => true,
		JSXChild::ExpressionContainer(value) => literal(&value.expression),
		_ => false,
	}
}
