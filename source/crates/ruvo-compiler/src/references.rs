//! 取り込んだ名前への参照を `__m0.a` の形に書き換える。
//! 名前を変える宣言は、宣言と参照の両方を書き換える。

use std::collections::{HashMap, HashSet};

use oxc::ast::ast::{
	AssignmentTargetPropertyIdentifier, BindingIdentifier, BindingPattern, BindingProperty,
	CallExpression, ExportFromDeclaration, ExportNamedDeclaration, Expression, IdentifierReference,
	ImportDeclaration, ObjectProperty, TaggedTemplateExpression,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{Scoping, SymbolId};
use oxc::span::{GetSpan, Span};

/// 取り込んだ名前への参照を書き換える。
pub(crate) struct References<'s> {
	pub(crate) scoping: &'s Scoping,
	pub(crate) bindings: &'s HashMap<SymbolId, String>,
	/// 呼び出される側にある参照の開始位置。`this` を渡さないよう包む。
	pub(crate) callees: HashSet<u32>,
	pub(crate) edits: Vec<(Span, String)>,
}

impl References<'_> {
	/// 参照先が import の束縛なら書き換え後の式を返す。
	fn target(&self, identifier: &IdentifierReference) -> Option<&String> {
		let reference = identifier.reference_id.get()?;
		let symbol = self.scoping.get_reference(reference).symbol_id()?;

		self.bindings.get(&symbol)
	}

	/// 名前を変える宣言なら、新しい名前を返す。
	fn renamed(&self, identifier: &BindingIdentifier) -> Option<&String> {
		self.bindings.get(&identifier.symbol_id.get()?)
	}

	/// 省略形の `{ a }` に、読む項目の名前を足して `{ a: a }` にする。
	fn name_property(&mut self, span: Span, name: &str) {
		self.edits
			.push((Span::empty(span.start), format!("{name}: ")));
	}
}

impl<'a> Visit<'a> for References<'_> {
	/// 通常の参照。
	fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
		if let Some(target) = self.target(identifier) {
			let call = self.callees.contains(&identifier.span.start);
			let text = if call {
				format!("(0, {target})")
			} else {
				target.clone()
			};

			self.edits.push((identifier.span, text));
		}
	}

	/// 呼び出し先を記録する。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		if let Expression::Identifier(callee) = &call.callee {
			self.callees.insert(callee.span().start);
		}

		walk::walk_call_expression(self, call);
	}

	/// タグ付きテンプレートも呼び出しになる。
	fn visit_tagged_template_expression(&mut self, tagged: &TaggedTemplateExpression<'a>) {
		if let Expression::Identifier(tag) = &tagged.tag {
			self.callees.insert(tag.span.start);
		}

		walk::walk_tagged_template_expression(self, tagged);
	}

	/// `{ a }` は `{ a: __m0.a }` にする。
	fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
		if property.shorthand
			&& let Expression::Identifier(identifier) = &property.value
			&& let Some(target) = self.target(identifier)
		{
			self.edits
				.push((property.span, format!("{}: {target}", identifier.name)));
			return;
		}

		walk::walk_object_property(self, property);
	}

	/// 名前を変える宣言。import の束縛は文ごと消すので、ここには来ない。
	fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
		if let Some(name) = self.renamed(identifier) {
			self.edits.push((identifier.span, name.clone()));
		}
	}

	/// `const { a } = b` の `a` の名前を変えても、読む項目は変えない。
	fn visit_binding_property(&mut self, property: &BindingProperty<'a>) {
		let bound = match &property.value {
			BindingPattern::AssignmentPattern(pattern) => &pattern.left,
			value => value,
		};

		if property.shorthand
			&& let BindingPattern::BindingIdentifier(identifier) = bound
			&& self.renamed(identifier).is_some()
		{
			self.name_property(property.span, identifier.name.as_str());
		}

		walk::walk_binding_property(self, property);
	}

	/// `({ a } = b)` も同じ。
	fn visit_assignment_target_property_identifier(
		&mut self,
		property: &AssignmentTargetPropertyIdentifier<'a>,
	) {
		if self.target(&property.binding).is_some() {
			self.name_property(property.span, property.binding.name.as_str());
		}

		walk::walk_assignment_target_property_identifier(self, property);
	}

	/// 文ごと消すので中は書き換えない。
	fn visit_import_declaration(&mut self, _: &ImportDeclaration<'a>) {}
	/// 文ごと消すので中は書き換えない。
	fn visit_export_named_declaration(&mut self, _: &ExportNamedDeclaration<'a>) {}
	/// 文ごと消すので中は書き換えない。
	fn visit_export_from_declaration(&mut self, _: &ExportFromDeclaration<'a>) {}
}
