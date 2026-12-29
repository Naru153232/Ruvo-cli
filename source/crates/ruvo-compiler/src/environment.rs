//! npm のパッケージの、開発用と配布用の分岐を変換の前に一方にする。
//!
//! Ruvo は依存パッケージの `process.env.NODE_ENV` を常に `"production"` にするので、
//! 実行されない分岐と、そこからだけ `require` するファイルはアプリに入れない。

use oxc::allocator::{Allocator, TakeIn};
use oxc::ast::ast::{
	BinaryExpression, Expression, Function, Program, Statement, VariableDeclaration,
	VariableDeclarationKind,
};
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{Visit, VisitMut, walk_mut};
use oxc::span::GetSpan;
use oxc::syntax::operator::{BinaryOperator, LogicalOperator, UnaryOperator};
use oxc::syntax::scope::ScopeFlags;

/// 実行されない分岐を取り除く。
pub(crate) fn prune<'a>(allocator: &'a Allocator, program: &mut Program<'a>) {
	let mut pruner = Pruner {
		builder: AstBuilder::new(allocator),
	};

	pruner.visit_program(program);
}

/// `process.env.NODE_ENV` を読む式か。
fn is_mode(expression: &Expression) -> bool {
	let Expression::StaticMemberExpression(mode) = expression.without_parentheses() else {
		return false;
	};
	let Expression::StaticMemberExpression(env) = &mode.object else {
		return false;
	};

	mode.property.name == "NODE_ENV"
		&& env.property.name == "env"
		&& matches!(&env.object, Expression::Identifier(process) if process.name == "process")
}

/// `process.env.NODE_ENV` と文字列の比較の結果。
fn compare(binary: &BinaryExpression) -> Option<bool> {
	let other = if is_mode(&binary.left) {
		&binary.right
	} else if is_mode(&binary.right) {
		&binary.left
	} else {
		return None;
	};
	let Expression::StringLiteral(text) = other.without_parentheses() else {
		return None;
	};
	let is_equal = text.value == "production";

	match binary.operator {
		BinaryOperator::Equality | BinaryOperator::StrictEquality => Some(is_equal),
		BinaryOperator::Inequality | BinaryOperator::StrictInequality => Some(!is_equal),
		_ => None,
	}
}

/// ビルドの時点で真偽が決まる条件なら、その値。
fn known(expression: &Expression) -> Option<bool> {
	match expression.without_parentheses() {
		Expression::BinaryExpression(binary) => compare(binary),
		Expression::BooleanLiteral(value) => Some(value.value),
		Expression::UnaryExpression(unary) if unary.operator == UnaryOperator::LogicalNot => {
			known(&unary.argument).map(|value| !value)
		}
		Expression::LogicalExpression(logical) => match (logical.operator, known(&logical.left)) {
			(LogicalOperator::And, Some(false)) => Some(false),
			(LogicalOperator::Or, Some(true)) => Some(true),
			(LogicalOperator::And | LogicalOperator::Or, Some(_)) => known(&logical.right),
			_ => None,
		},
		_ => None,
	}
}

/// 分岐の外からも見える宣言を含むか。含む分岐は取り除かない。
#[derive(Default)]
struct Hoisted {
	is_found: bool,
}

impl<'a> Visit<'a> for Hoisted {
	/// `var` は関数の全体で有効になる。
	fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
		self.is_found |= declaration.kind == VariableDeclarationKind::Var;
	}

	/// 名前のある関数の宣言。内側の `var` は外に出ないので調べない。
	fn visit_function(&mut self, function: &Function<'a>, _flags: ScopeFlags) {
		self.is_found |= function.is_declaration();
	}
}

/// 取り除いても外の名前が変わらない文か。
fn removable(statement: &Statement) -> bool {
	let mut hoisted = Hoisted::default();

	hoisted.visit_statement(statement);
	!hoisted.is_found
}

struct Pruner<'a> {
	builder: AstBuilder<'a>,
}

impl<'a> VisitMut<'a> for Pruner<'a> {
	/// 条件が決まる `if` を、実行される側の文にする。
	fn visit_statement(&mut self, statement: &mut Statement<'a>) {
		if let Statement::IfStatement(branch) = statement
			&& let Some(value) = known(&branch.test)
		{
			let span = branch.span;
			let dropped = if value {
				branch.alternate.as_ref()
			} else {
				Some(&branch.consequent)
			};

			if dropped.is_none_or(removable) {
				let kept = if value {
					Some(branch.consequent.take_in(&self.builder))
				} else {
					branch.alternate.take()
				};

				*statement =
					kept.unwrap_or_else(|| Statement::new_empty_statement(span, &self.builder));
			}
		}

		walk_mut::walk_statement(self, statement);
	}

	/// 条件が決まる三項演算子と `&&` / `||` を、実行される側の式にする。
	fn visit_expression(&mut self, expression: &mut Expression<'a>) {
		match expression {
			Expression::ConditionalExpression(choice) => {
				if let Some(value) = known(&choice.test) {
					let kept = if value {
						&mut choice.consequent
					} else {
						&mut choice.alternate
					};

					*expression = kept.take_in(&self.builder);
				}
			}
			Expression::LogicalExpression(logical) => {
				let span = logical.left.span();

				match (logical.operator, known(&logical.left)) {
					(LogicalOperator::And, Some(true)) | (LogicalOperator::Or, Some(false)) => {
						*expression = logical.right.take_in(&self.builder);
					}
					(LogicalOperator::And, Some(false)) => {
						*expression = Expression::new_boolean_literal(span, false, &self.builder);
					}
					(LogicalOperator::Or, Some(true)) => {
						*expression = Expression::new_boolean_literal(span, true, &self.builder);
					}
					_ => {}
				}
			}
			_ => {}
		}

		walk_mut::walk_expression(self, expression);
	}
}
