//! 依存配列のない `useEffect` に、関数が参照する属性とローカル変数の一覧を足す。
//!
//! `useEffect(fn)` を `useEffect(fn, undefined, [a, props?.b])` にする。state と computed の
//! 読み取りは SDK が実行時に追跡するので、ここでは再描画で入れ替わる値だけを集める。
//! 呼び出しより後で宣言する値を参照する場合は、何も足さない(SDK は描画のたびに再実行する)。

use std::collections::HashSet;

use oxc::ast::ast::{
	Argument, AssignmentExpression, AssignmentTarget, CallExpression, Expression, FormalParameter,
	IdentifierReference, ImportDeclarationSpecifier, Program, SimpleAssignmentTarget, Statement,
	StaticMemberExpression, TSType, UpdateExpression,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{ScopeId, Scoping, SemanticBuilder, SymbolId};
use oxc::span::GetSpan;

use crate::module::name_of;

/// `(挿入位置, 足す文字列)` を返す。`ruvo` の useEffect を取り込んでいなければ空。
pub(crate) fn captures(program: &Program<'_>) -> Vec<(u32, String)> {
	let mut locals = Vec::new();

	for statement in &program.body {
		let Statement::ImportDeclaration(import) = statement else {
			continue;
		};

		if import.source.value.as_str() != Some("ruvo") {
			continue;
		}

		for specifier in import.specifiers.iter().flatten() {
			if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier
				&& name_of(&named.imported) == "useEffect"
			{
				locals.push(&named.local);
			}
		}
	}

	if locals.is_empty() {
		return Vec::new();
	}

	let scoping = SemanticBuilder::new()
		.build(program)
		.semantic
		.into_scoping();
	let effects = (locals.iter())
		.filter_map(|local| local.symbol_id.get())
		.collect();
	let mut finder = Finder {
		scoping,
		effects,
		parameters: HashSet::new(),
		found: Vec::new(),
	};

	finder.visit_program(program);
	finder.found
}

struct Finder {
	scoping: Scoping,
	effects: HashSet<SymbolId>,
	/// 名前だけで受け取る引数。属性のオブジェクトは、中の値まで比べる。
	parameters: HashSet<SymbolId>,
	found: Vec<(u32, String)>,
}

/// 参照が指す束縛。グローバルなら None。
fn symbol_of(scoping: &Scoping, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
	let reference = identifier.reference_id.get()?;

	scoping.get_reference(reference).symbol_id()
}

impl<'a> Visit<'a> for Finder {
	/// 引数の束縛を覚える。本体より先に訪れる。
	fn visit_formal_parameter(&mut self, parameter: &FormalParameter<'a>) {
		if let Some(symbol) = parameter
			.pattern
			.get_binding_identifier()
			.and_then(|name| name.symbol_id.get())
		{
			self.parameters.insert(symbol);
		}

		walk::walk_formal_parameter(self, parameter);
	}

	/// 引数が 1 つの useEffect を調べる。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		walk::walk_call_expression(self, call);

		let Expression::Identifier(callee) = &call.callee else {
			return;
		};

		if !symbol_of(&self.scoping, callee).is_some_and(|symbol| self.effects.contains(&symbol)) {
			return;
		}

		let [argument] = &call.arguments[..] else {
			return;
		};
		let scope = match argument {
			Argument::ArrowFunctionExpression(arrow) => arrow.scope_id.get(),
			Argument::FunctionExpression(function) => function.scope_id.get(),
			Argument::SpreadElement(_) => return,
			_ => None,
		};
		let mut collect = Collect {
			finder: self,
			scope,
			call: call.span.start,
			names: Vec::new(),
			ready: true,
		};

		collect.visit_argument(argument);

		if collect.ready {
			let text = format!(", undefined, [{}]", collect.names.join(", "));

			self.found.push((argument.span().end, text));
		}
	}
}

/// useEffect に渡した式が参照する、関数の外のローカルな値を集める。
struct Collect<'f> {
	finder: &'f Finder,
	/// 渡した関数のスコープ。関数の式でなければ None。
	scope: Option<ScopeId>,
	/// useEffect の呼び出しの開始位置。
	call: u32,
	names: Vec<String>,
	/// 一覧を呼び出しの位置で評価できるか。
	ready: bool,
}

impl Collect<'_> {
	/// 関数の外で宣言し、モジュール直下ではない束縛を返す。
	fn local(&mut self, identifier: &IdentifierReference<'_>) -> Option<SymbolId> {
		let scoping = &self.finder.scoping;
		let symbol = symbol_of(scoping, identifier)?;
		let declared = scoping.symbol_scope_id(symbol);
		let inside = scoping
			.scope_ancestors(declared)
			.any(|scope| Some(scope) == self.scope);

		if declared == scoping.root_scope_id() || inside {
			return None;
		}

		// 後で宣言する値は、ここで読むと例外になる。
		if scoping.symbol_span(symbol).start > self.call {
			self.ready = false;
		}

		Some(symbol)
	}

	/// 一覧に重複なく足す。
	fn add(&mut self, name: String) {
		if !self.names.contains(&name) {
			self.names.push(name);
		}
	}

	/// 関数の外で受け取った引数を指すか。
	fn parameter(&mut self, identifier: &IdentifierReference<'_>) -> bool {
		self.local(identifier)
			.is_some_and(|symbol| self.finder.parameters.contains(&symbol))
	}

	/// `a?.b?.c` の形で足す。`.value` の手前で止め、state の読み取りは実行時の追跡に任せる。
	fn path<'p>(&mut self, root: &str, properties: impl Iterator<Item = &'p str>) {
		let mut name = root.to_string();

		for property in properties {
			if property == "value" {
				break;
			}

			name.push_str("?.");
			name.push_str(property);
		}

		self.add(name);
	}

	/// 引数か、引数から始まる `a.b` なら、それを足して true を返す。
	fn member(&mut self, expression: &Expression<'_>) -> bool {
		let mut path = Vec::new();
		let mut object = expression;

		while let Expression::StaticMemberExpression(member) = object {
			path.push(member.property.name.as_str());
			object = &member.object;
		}

		let Expression::Identifier(root) = object else {
			return false;
		};

		if !self.parameter(root) {
			return false;
		}

		self.path(root.name.as_str(), path.into_iter().rev());
		true
	}
}

impl<'a> Visit<'a> for Collect<'_> {
	/// 型の中の名前は値ではない。
	fn visit_ts_type(&mut self, _: &TSType<'a>) {}

	/// ローカルな値の参照を足す。
	fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
		if self.local(identifier).is_some() {
			self.add(identifier.name.to_string());
		}
	}

	/// 属性の読み取りは、読んだ値まで比べる。
	fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
		let mut path = vec![member.property.name.as_str()];
		let mut object = &member.object;

		while let Expression::StaticMemberExpression(inner) = object {
			path.push(inner.property.name.as_str());
			object = &inner.object;
		}

		if let Expression::Identifier(root) = object
			&& self.parameter(root)
		{
			self.path(root.name.as_str(), path.into_iter().rev());
			return;
		}

		walk::walk_static_member_expression(self, member);
	}

	/// メソッド呼び出しは、呼び出し先の持ち主を比べる。配列の `map` などは変化しないため。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		if let Expression::StaticMemberExpression(member) = &call.callee
			&& self.member(&member.object)
		{
			for argument in &call.arguments {
				self.visit_argument(argument);
			}

			return;
		}

		walk::walk_call_expression(self, call);
	}

	/// 書き込み先は、書き込むオブジェクトを比べる。
	fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
		if let AssignmentTarget::StaticMemberExpression(member) = &assignment.left
			&& self.member(&member.object)
		{
			self.visit_expression(&assignment.right);
			return;
		}

		walk::walk_assignment_expression(self, assignment);
	}

	/// `props.ref.count++` も書き込みとして扱う。
	fn visit_update_expression(&mut self, update: &UpdateExpression<'a>) {
		if let SimpleAssignmentTarget::StaticMemberExpression(member) = &update.argument
			&& self.member(&member.object)
		{
			return;
		}

		walk::walk_update_expression(self, update);
	}
}
