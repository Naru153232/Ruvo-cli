//! コンポーネント直下の effect と computed のうち、描画をまたいで使い回せるものを見つける。
//!
//! 渡した関数が参照するのが、モジュール直下の値、グローバル、関数自身の中の変数、
//! 同じコンポーネントの `const x = state(...)` と、ここで使い回すと決めた computed だけなら、
//! どの描画で作った関数でも同じ結果になる。その呼び出しに通し番号のキーを足し、SDK は
//! キーのあるものを最初の 1 回だけ作る。属性やローカル変数を参照する関数には足さない。

use std::collections::HashSet;

use oxc::ast::ast::{
	Argument, BindingPattern, CallExpression, Expression, IdentifierReference,
	ImportDeclarationSpecifier, Program, Statement, VariableDeclarationKind,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{ScopeId, Scoping, SemanticBuilder, SymbolId};
use oxc::span::GetSpan;

use crate::module::name_of;

pub(crate) struct Stable {
	scoping: Scoping,
	/// `ruvo` から取り込んだ state、effect、computed の束縛。
	states: HashSet<SymbolId>,
	effects: HashSet<SymbolId>,
	computeds: HashSet<SymbolId>,
}

impl Stable {
	/// effect か computed を `ruvo` から取り込んでいるファイルだけ、束縛を解析する。
	pub(crate) fn new(program: &Program<'_>) -> Option<Self> {
		let mut names = Vec::new();

		for statement in &program.body {
			let Statement::ImportDeclaration(import) = statement else {
				continue;
			};

			if import.source.value.as_str() != Some("ruvo") {
				continue;
			}

			for specifier in import.specifiers.iter().flatten() {
				if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier {
					names.push((name_of(&named.imported), &named.local));
				}
			}
		}

		if !(names.iter()).any(|(name, _)| matches!(name.as_str(), "effect" | "computed")) {
			return None;
		}

		let scoping = SemanticBuilder::new()
			.build(program)
			.semantic
			.into_scoping();
		let bound = |wanted: &str| -> HashSet<SymbolId> {
			(names.iter())
				.filter(|(name, _)| name == wanted)
				.filter_map(|(_, local)| local.symbol_id.get())
				.collect()
		};

		Some(Stable {
			states: bound("state"),
			effects: bound("effect"),
			computeds: bound("computed"),
			scoping,
		})
	}

	/// 参照が指す束縛。グローバルなら None。
	fn symbol(&self, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
		let reference = identifier.reference_id.get()?;

		self.scoping.get_reference(reference).symbol_id()
	}

	/// 呼び出し先が `set` のどれかを指していれば、その呼び出しを返す。
	fn call<'b, 'a>(
		&self,
		expression: &'b Expression<'a>,
		set: &HashSet<SymbolId>,
	) -> Option<&'b CallExpression<'a>> {
		let Expression::CallExpression(call) = expression.get_inner_expression() else {
			return None;
		};

		let Expression::Identifier(callee) = &call.callee else {
			return None;
		};

		(self.symbol(callee))
			.is_some_and(|symbol| set.contains(&symbol))
			.then_some(&**call)
	}

	/// 引数が関数 1 つだけで、その関数が使い回せるなら、キーを足す位置を返す。
	fn keyable(&self, call: &CallExpression<'_>, kept: &HashSet<SymbolId>) -> Option<u32> {
		if call.arguments.len() != 1 {
			return None;
		}

		let scope = match &call.arguments[0] {
			Argument::ArrowFunctionExpression(arrow) => arrow.scope_id.get()?,
			Argument::FunctionExpression(function) => function.scope_id.get()?,
			_ => return None,
		};
		let mut check = Closed {
			stable: self,
			scope,
			kept,
			closed: true,
		};

		check.visit_argument(&call.arguments[0]);
		check.closed.then(|| call.arguments[0].span().end)
	}

	/// コンポーネントの本体を上から調べ、`(挿入位置, 足す文字列)` を返す。
	pub(crate) fn keys(&self, body: &[Statement<'_>]) -> Vec<(u32, String)> {
		let mut kept = HashSet::new();
		let mut found = Vec::new();

		for statement in body {
			match statement {
				Statement::VariableDeclaration(declaration) => {
					if declaration.kind != VariableDeclarationKind::Const {
						continue;
					}

					for declarator in &declaration.declarations {
						let BindingPattern::BindingIdentifier(name) = &declarator.id else {
							continue;
						};

						let (Some(symbol), Some(init)) = (name.symbol_id.get(), &declarator.init)
						else {
							continue;
						};

						if self.call(init, &self.states).is_some() {
							kept.insert(symbol);
						} else if let Some(call) = self.call(init, &self.computeds)
							&& let Some(at) = self.keyable(call, &kept)
						{
							found.push((at, format!(", \"{}\"", found.len())));
							kept.insert(symbol);
						}
					}
				}
				Statement::ExpressionStatement(statement) => {
					if let Some(call) = self.call(&statement.expression, &self.effects)
						&& let Some(at) = self.keyable(call, &kept)
					{
						found.push((at, format!(", \"{}\"", found.len())));
					}
				}
				_ => {}
			}
		}

		found
	}
}

/// 関数の中の参照が、描画ごとに変わる値を指していないかを調べる。
struct Closed<'s> {
	stable: &'s Stable,
	/// 調べている関数のスコープ。
	scope: ScopeId,
	kept: &'s HashSet<SymbolId>,
	closed: bool,
}

impl<'a> Visit<'a> for Closed<'_> {
	/// モジュール直下、関数自身の中、使い回す state と computed 以外を指せば使い回せない。
	fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
		let Some(symbol) = self.stable.symbol(identifier) else {
			return;
		};

		let scoping = &self.stable.scoping;
		let declared = scoping.symbol_scope_id(symbol);
		let inside = scoping
			.scope_ancestors(declared)
			.any(|scope| scope == self.scope);

		if declared != scoping.root_scope_id() && !inside && !self.kept.contains(&symbol) {
			self.closed = false;
		}
	}

	/// `this` は呼び出し方で変わるため、使い回さない。
	fn visit_this_expression(&mut self, expression: &oxc::ast::ast::ThisExpression) {
		self.closed = false;
		walk::walk_this_expression(self, expression);
	}
}
