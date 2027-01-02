//! SDK が実際に公開する値を、名前付き import の振り分け結果と照合する。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use oxc::ast::ast::{Expression, ObjectPropertyKind};

use super::{Allocator, Parser, SDK_SOURCES, SourceType, Statement, exports};
use crate::sdk::lookup;

/// 型と補助の宣言が消えた JS から、Engine が受け取る公開名を集める。
fn runtime_names(id: &str) -> BTreeSet<String> {
	let module = &lookup(id).unwrap().unwrap().module;
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, &module.code, SourceType::mjs()).parse();

	assert!(parsed.diagnostics.is_empty(), "{id}");
	let mut names = BTreeSet::new();

	for statement in &parsed.program.body {
		let Statement::ExpressionStatement(statement) = statement else {
			continue;
		};
		let Expression::CallExpression(call) = &statement.expression else {
			continue;
		};

		if !matches!(&call.callee, Expression::Identifier(name) if name.name == "__export") {
			continue;
		}

		let Some(Expression::ObjectExpression(object)) = call.arguments[0].as_expression() else {
			panic!("{id} の公開名を取得できません");
		};

		for item in &object.properties {
			if let ObjectPropertyKind::ObjectProperty(item) = item {
				names.insert(item.key.static_name().unwrap().as_str().unwrap().to_owned());
			}
		}
	}

	names
}

/// 窓口の全公開名を解決でき、振り分けた先にも同じ名前が存在する。
#[test]
fn all_runtime_exports_have_matching_targets() {
	for id in ["ruvo", "ruvo/device", "ruvo/react-native"] {
		let mut names = runtime_names(id);
		let table = exports(id).unwrap();
		let mut implementations = BTreeMap::new();

		if id == "ruvo" {
			names.extend(runtime_names("ruvo/core"));
		}

		assert_eq!(names, table.keys().cloned().collect(), "{id}");

		for (name, target) in table {
			let available = implementations
				.entry(target)
				.or_insert_with(|| runtime_names(target));

			assert!(available.contains(&name), "{id}.{name} → {target}");
		}
	}
}

/// npm で公開する各実装と埋め込みのモジュールで ID、ファイル名、内容が一致する。
#[test]
fn embedded_modules_match_the_sdk_manifest() {
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/ruvo");
	let manifest: serde_json::Value =
		serde_json::from_str(&std::fs::read_to_string(root.join("package.json")).unwrap()).unwrap();
	let mut embedded: BTreeMap<_, _> = SDK_SOURCES
		.iter()
		.map(|(id, file, text)| (*id, (*file, *text)))
		.collect();

	assert_eq!(embedded.len(), SDK_SOURCES.len());

	for (key, path) in manifest["exports"].as_object().unwrap() {
		let Some(path) = path.as_str() else {
			continue;
		};

		// 設定の定義は実行時に取り込まず、アプリの型検査でだけ読む。
		if !path.ends_with(".ts") || path.ends_with(".d.ts") || key == "./config" {
			continue;
		}

		let id = key.replacen('.', "ruvo", 1);
		let (file, text) = embedded
			.remove(id.as_str())
			.unwrap_or_else(|| panic!("{id}"));
		let path = root.join(path);

		assert_eq!(path.file_name().unwrap(), file);
		assert_eq!(text, std::fs::read_to_string(path).unwrap(), "{id}");
	}

	assert!(embedded.is_empty(), "{:?}", embedded.keys());
}

/// Markdown の解析は文書内の処理だけで完結し、表示のモジュールや循環に依存しない。
#[test]
fn markdown_parser_is_self_contained() {
	/// 型の消去後に残る import だけを順にたどる。
	fn visit(id: &str, path: &mut BTreeSet<String>, done: &mut BTreeSet<String>) {
		if done.contains(id) {
			return;
		}

		assert!(path.insert(id.into()), "循環した参照: {id} {path:?}");
		assert!(id.starts_with("ruvo/markdown-"), "表示への依存: {id}");

		let module = lookup(id).unwrap_or_else(|| panic!("{id}")).unwrap();

		for import in &module.imports {
			visit(&import.id, path, done);
		}

		path.remove(id);
		done.insert(id.into());
	}

	let entry = "ruvo/markdown-parser";
	let expected = ["decodeEntities", "parseMarkdown", "plainText"].map(String::from);
	let mut modules = BTreeSet::new();

	visit(entry, &mut BTreeSet::new(), &mut modules);
	assert_eq!(runtime_names(entry), expected.into());
	assert!(modules.contains("ruvo/markdown-entities"));
	assert!(!modules.contains("ruvo/markdown-html"));
	assert!(!modules.contains("ruvo/markdown-highlight"));
}
