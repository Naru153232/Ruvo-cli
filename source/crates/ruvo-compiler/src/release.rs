//! 配布用のコードから、開発時の再読み込みにだけ使う情報を取り除く。
//!
//! 取り除くのは、コンポーネントに付けた `$$ruvo` の識別子、state に足した変数名のキー、
//! 依存パッケージに残っている `sourceMappingURL` のコメント。配布版では state は宣言の順で、
//! コンポーネントは関数そのもので区別できるため、動作は変わらない。

use std::collections::HashSet;

use oxc::allocator::Allocator;
use oxc::ast::ast::{
	Argument, AssignmentTarget, CallExpression, Expression, ExpressionStatement, Program, Statement,
};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType, Span};

/// state を公開する組み込みモジュール。ここから取り込んだ呼び出しだけを対象にする。
const STATE_MODULES: [&str; 3] = ["ruvo", "ruvo/core", "ruvo/state"];

/// 配布機能の判定と構文木を共有し、開発用の情報を除く。解析できなければ何も変えない。
pub(crate) fn strip(code: &str, inspect: impl FnOnce(&Program<'_>)) -> String {
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, code, SourceType::mjs()).parse();

	if !parsed.diagnostics.is_empty() {
		return code.to_string();
	}

	inspect(&parsed.program);
	let mut finder = Finder {
		sdk: sdk_bindings(&parsed.program),
		remove: Vec::new(),
	};

	finder.visit_program(&parsed.program);

	for comment in &parsed.program.comments {
		let text = comment.span.source_text(code);

		if text.contains("# sourceMappingURL=") || text.contains("@ sourceMappingURL=") {
			finder.remove.push(comment.span);
		}
	}

	finder.remove.sort_by_key(|span| span.start);

	let mut stripped = code.to_string();

	for span in finder.remove.iter().rev() {
		let range = span.start as usize..span.end as usize;
		// エラーの位置を元の行に戻せるように、行数は変えない。
		let lines = "\n".repeat(stripped[range.clone()].matches('\n').count());

		stripped.replace_range(range, &lines);
	}

	stripped
}

/// `const __m0 = __import("ruvo/state")` の形で束縛した名前を集める。
fn sdk_bindings<'a>(program: &Program<'a>) -> HashSet<&'a str> {
	let mut names = HashSet::new();

	for statement in &program.body {
		let Statement::VariableDeclaration(declaration) = statement else {
			continue;
		};

		for declarator in &declaration.declarations {
			let Some(Expression::CallExpression(call)) = &declarator.init else {
				continue;
			};

			let from_sdk = matches!(&call.callee, Expression::Identifier(name) if name.name == "__import")
				&& matches!(
					call.arguments.first(),
					Some(Argument::StringLiteral(id))
						if id.value.as_str().is_some_and(|id| STATE_MODULES.contains(&id))
				);

			if from_sdk && let Some(name) = declarator.id.get_binding_identifier() {
				names.insert(name.name.as_str());
			}
		}
	}

	names
}

struct Finder<'a> {
	sdk: HashSet<&'a str>,
	/// 取り除く範囲。互いに重ならない。
	remove: Vec<Span>,
}

impl<'a> Finder<'a> {
	/// `(0, __m0.state)` や `__m0.useState` のように、SDK の state を指す式か。
	fn is_state(&self, callee: &Expression<'a>) -> bool {
		let target = match callee.get_inner_expression() {
			Expression::SequenceExpression(sequence) => sequence.expressions.last(),
			other => Some(other),
		};

		let Some(Expression::StaticMemberExpression(member)) = target else {
			return false;
		};

		matches!(member.property.name.as_str(), "state" | "useState")
			&& matches!(&member.object, Expression::Identifier(object) if self.sdk.contains(object.name.as_str()))
	}
}

impl<'a> Visit<'a> for Finder<'a> {
	/// `App.$$ruvo = "src/App.tsx#App";` の文を除く。
	fn visit_expression_statement(&mut self, statement: &ExpressionStatement<'a>) {
		if let Expression::AssignmentExpression(assignment) = &statement.expression
			&& let AssignmentTarget::StaticMemberExpression(member) = &assignment.left
			&& member.property.name == "$$ruvo"
			&& matches!(assignment.right, Expression::StringLiteral(_))
		{
			self.remove.push(statement.span);
			return;
		}

		walk::walk_expression_statement(self, statement);
	}

	/// `state(0, "count")` の 2 番目の引数を除く。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		if call.arguments.len() == 2
			&& matches!(call.arguments[1], Argument::StringLiteral(_))
			&& self.is_state(&call.callee)
		{
			let start = call.arguments[0].span().end;
			let end = call.arguments[1].span().end;

			self.remove.push(Span::new(start, end));
		}

		walk::walk_call_expression(self, call);
	}
}
