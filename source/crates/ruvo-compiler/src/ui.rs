//! JSX の構文と束縛から、記述が固定の組み込み要素と実行時に決まる要素を数える。

use std::collections::{BTreeMap, HashSet};

use oxc::ast::ast::{
	ImportDeclarationSpecifier, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild,
	JSXElement, JSXElementName, JSXExpression, Program, Statement,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{Scoping, SymbolId};
use serde::Serialize;

use crate::module::name_of;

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
pub(crate) fn count(program: &Program<'_>, scoping: &Scoping) -> UiCounts {
	let mut hosts = HashSet::new();

	for statement in &program.body {
		let Statement::ImportDeclaration(import) = statement else {
			continue;
		};

		if !matches!(import.source.value.as_str(), Some("ruvo" | "ruvo/core")) {
			continue;
		}

		for specifier in import.specifiers.iter().flatten() {
			if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier
				&& matches!(
					name_of(&named.imported).as_str(),
					"View" | "Text" | "Button" | "Image"
				)
				&& let Some(id) = named.local.symbol_id.get()
			{
				hosts.insert(id);
			}
		}
	}

	let mut visitor = Elements {
		hosts,
		scoping,
		counts: UiCounts::default(),
	};

	visitor.visit_program(program);
	visitor.counts
}

struct Elements<'s> {
	hosts: HashSet<SymbolId>,
	scoping: &'s Scoping,
	counts: UiCounts,
}

impl Elements<'_> {
	/// 入力欄の値は利用者が変更できるため、固定扱いしない。
	fn host(&self, name: &JSXElementName<'_>) -> bool {
		match name {
			JSXElementName::Identifier(tag) => {
				matches!(tag.name.as_str(), "view" | "text" | "button" | "image")
			}
			JSXElementName::IdentifierReference(tag) => tag
				.reference_id
				.get()
				.and_then(|reference| self.scoping.get_reference(reference).symbol_id())
				.is_some_and(|id| self.hosts.contains(&id)),
			_ => false,
		}
	}
}

impl<'a> Visit<'a> for Elements<'_> {
	/// 子を先に一度だけ調べる。動的な子孫があれば親も固定扱いしない。
	fn visit_jsx_element(&mut self, element: &JSXElement<'a>) {
		let previous = self.counts;

		walk::walk_jsx_element(self, element);
		let opening = &element.opening_element;

		if previous.dynamic_elements != self.counts.dynamic_elements
			|| !self.host(&opening.name)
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
