//! ruvo.config.ts を実行せず、設定リテラルだけを読み取る。

use oxc::allocator::Allocator;
use oxc::ast::ast::{
	Comment, Expression, ImportDeclaration, ImportDeclarationSpecifier, ModuleExportName,
	ObjectExpression, ObjectPropertyKind, PropertyKey, Statement,
};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};
use serde_json::{Map, Value};

use crate::{Diagnostics, diagnostics};

mod migrate;
pub use migrate::migrate_config;

pub const CONFIG_FILE: &str = "ruvo.config.ts";
pub const MAX_CONFIG_BYTES: usize = 64 * 1024;

/// 設定の冒頭で取り込めるのは、型補完に使う defineConfig だけ。
fn config_import(import: &ImportDeclaration) -> bool {
	import.source.value.as_str() == Some("ruvo/config")
		&& import.import_kind.is_value()
		&& import.phase.is_none()
		&& import.with_clause.is_none()
		&& matches!(import.specifiers.as_ref().map(|list| list.as_slice()), Some([ImportDeclarationSpecifier::ImportSpecifier(s)])
			if matches!(&s.imported, ModuleExportName::IdentifierName(name) if name.name == "defineConfig")
				&& s.local.name == "defineConfig" && s.import_kind.is_value())
}

/// export default のオブジェクト、または defineConfig の唯一の引数を取り出す。
pub fn parse_config(source: &str) -> Result<Value, Diagnostics> {
	with_config(source, |value, _, _| value)
}

/// 構文検査もリテラル検査も通った設定だけを、読み取りと移行の双方に渡す。
fn with_config<T>(
	source: &str,
	read: impl FnOnce(Value, &ObjectExpression<'_>, &[Comment]) -> T,
) -> Result<T, Diagnostics> {
	let reader = Reader(source);

	if source.len() > MAX_CONFIG_BYTES {
		return Err(reader.error(0, "The config file must be 64 KiB or smaller"));
	}

	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, source, SourceType::ts()).parse();

	if let Some(error) = parsed.diagnostics.first() {
		let at = error.labels.iter().next().map_or(0, |label| label.offset());

		return Err(reader.error(at, &error.message));
	}

	let body = parsed.program.body.as_slice();
	let (wrapped, export) = match body {
		[
			Statement::ImportDeclaration(import),
			Statement::ExportDefaultDeclaration(export),
		] if config_import(import) => (true, export),
		[Statement::ExportDefaultDeclaration(export)] => (false, export),
		_ => {
			return Err(reader.error(
				0,
				"Use defineConfig from ruvo/config and write export default defineConfig({ ... })",
			));
		}
	};
	let expression = export
		.declaration
		.as_expression()
		.map(Expression::without_parentheses);
	let object = match (wrapped, expression) {
		(false, expr) => expr,
		(true, Some(Expression::CallExpression(call)))
			if matches!(&call.callee, Expression::Identifier(id) if id.name == "defineConfig")
				&& !call.optional
				&& call.type_arguments.is_none()
				&& call.arguments.len() == 1 =>
		{
			call.arguments[0].as_expression()
		}
		_ => None,
	};

	match object {
		Some(expr @ Expression::ObjectExpression(object)) => {
			let value = reader.literal(expr, 0)?;

			Ok(read(value, object, &parsed.program.comments))
		}
		_ => Err(reader.error(
			export.declaration.span().start,
			"The configuration must be an object",
		)),
	}
}

/// 原文の位置を保持し、未対応の構文は変換せずに報告する。
struct Reader<'s>(&'s str);

impl Reader<'_> {
	/// 日本語を含む設定でもエラーの列は文字数で表示する。
	fn error(&self, offset: u32, message: &str) -> Diagnostics {
		Diagnostics(vec![diagnostics::at(
			CONFIG_FILE,
			self.0,
			offset as usize,
			message,
		)])
	}

	/// スプレッド、メソッド、計算式、重複キーの黙殺を防ぐ。
	fn literal(&self, expr: &Expression, depth: usize) -> Result<Value, Diagnostics> {
		let start = expr.span().start;

		if depth > 8 {
			return Err(self.error(start, "The configuration is nested too deeply"));
		}

		match expr {
			Expression::StringLiteral(s) => s
				.value
				.as_str()
				.map(Value::from)
				.ok_or_else(|| self.error(start, "Invalid string")),
			Expression::BooleanLiteral(b) => Ok(Value::Bool(b.value)),
			// 整数は `buildNumber` などで整数として読めるように、整数のまま渡す。
			Expression::NumericLiteral(n) if n.value.is_finite() => {
				Ok(if n.value.fract() == 0.0 && n.value.abs() < 9e15 {
					Value::from(n.value as i64)
				} else {
					Value::from(n.value)
				})
			}
			Expression::ArrayExpression(array) => {
				let mut values = Vec::new();

				for item in &array.elements {
					let value = item.as_expression().ok_or_else(|| {
						self.error(item.span().start, "Specify each array value directly")
					})?;

					values.push(self.literal(value, depth + 1)?);
				}

				Ok(Value::Array(values))
			}
			Expression::ObjectExpression(object) => {
				let mut values = Map::new();

				for item in &object.properties {
					let offset = item.span().start;
					let invalid =
						|| self.error(offset, "Specify setting names and values directly");
					let ObjectPropertyKind::ObjectProperty(prop) = item else {
						return Err(invalid());
					};

					if prop.computed || prop.shorthand || prop.method {
						return Err(invalid());
					}

					let key = match &prop.key {
						PropertyKey::StaticIdentifier(id) => id.name.as_str(),
						PropertyKey::StringLiteral(s) => s.value.as_str().ok_or_else(invalid)?,
						_ => return Err(invalid()),
					};

					if key == "__proto__" || values.contains_key(key) {
						return Err(
							self.error(offset, "A setting name is not allowed or duplicated")
						);
					}

					values.insert(key.to_owned(), self.literal(&prop.value, depth + 1)?);
				}

				Ok(Value::Object(values))
			}
			_ => Err(self.error(
				start,
				"Config values must be strings, numbers, booleans, arrays or objects",
			)),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 仕様書の設定例を原文から抽出し、書式の互換性を守る。
	#[test]
	fn accepts_reference_example() {
		let spec = include_str!("../../../docs/initial-specification.md");
		let example = spec
			.split("# 34. 設定ファイル")
			.nth(1)
			.unwrap()
			.split("```ts")
			.nth(1)
			.unwrap()
			.split("```")
			.next()
			.unwrap();
		let config = parse_config(example).unwrap();

		assert_eq!(config["platforms"][2], "web");
		assert_eq!(config["development"]["preserveState"], true);
		assert_eq!(config["build"]["optimize"], "balanced");
		assert_eq!(
			parse_config("export default { 'name': '春' }").unwrap()["name"],
			"春"
		);
	}

	/// 値を実行すると副作用を持つ記述はすべて拒否する。
	#[test]
	fn rejects_dynamic_settings() {
		for code in [
			"import 'a'; export default {}",
			"export default { ...other }",
			"export default { ['name']: 'x' }",
			"export default { name: 'a', 'name': 'b' }",
			"export default { __proto__: {} }",
			"export default { get name() { return 'x'; } }",
			"export default { platforms: [,...a] }",
			"export default { name: process.env.NAME }",
			"export default { name: null }",
			"export default { build: ",
		] {
			assert!(parse_config(code).is_err(), "{code}");
		}

		let error = parse_config("export default {\n name: run()\n}").unwrap_err();

		assert_eq!((error.0[0].line, error.0[0].column), (Some(2), Some(8)));
	}
}
