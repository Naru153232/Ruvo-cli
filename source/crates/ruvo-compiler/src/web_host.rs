//! 配布用の Web ホストで、描画と入力の静的な依存だけを一つの ES モジュールにする。
//! アプリのコードは扱わない。実行時のローダーを増やさず、同名の束縛を直接参照する。

use std::collections::{BTreeMap, HashMap, HashSet};

use oxc::allocator::Allocator;
use oxc::ast::ast::{ImportDeclaration, ImportDeclarationSpecifier, Program, Statement};
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::{GetSpan, SourceType};

use crate::{Diagnostics, compact, diagnostics, module};

const ENTRY: &str = "surface.js";

/// ホストの JS 一覧を圧縮する。起動の入口と共有する部品は独立したファイルに残す。
pub fn compact_web_host(files: &mut BTreeMap<String, String>) -> Result<(), Diagnostics> {
	let mut group = Group::default();

	group.visit(ENTRY, files)?;
	group.check_scope()?;

	for name in group.exports.keys() {
		files.remove(name);
	}

	files.insert(ENTRY.into(), group.body);

	for (name, source) in files {
		*source = compact(name, source)?;
	}

	Ok(())
}

/// 読み込み済みの部品と、評価順に並べた本体。
#[derive(Default)]
struct Group {
	body: String,
	visiting: HashSet<String>,
	exports: HashMap<String, HashSet<String>>,
	globals: HashSet<String>,
}

impl Group {
	/// 依存先の初期化を先に、共有される部品を一度だけ出力する。
	fn visit(&mut self, name: &str, files: &BTreeMap<String, String>) -> Result<(), Diagnostics> {
		if self.exports.contains_key(name) {
			return Ok(());
		}

		if !self.visiting.insert(name.into()) {
			return Err(error(name, "Circular Web host dependency"));
		}

		let source = files
			.get(name)
			.ok_or_else(|| error(name, "Missing Web host file"))?;
		let allocator = Allocator::default();
		let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();

		if let Some(issue) = parsed.diagnostics.first() {
			return Err(error(name, &issue.message));
		}

		let record = parsed.module_record;

		if !record.dynamic_imports.is_empty() || !record.import_metas.is_empty() {
			return Err(error(
				name,
				"Move dynamic imports and import.meta out of the surface",
			));
		}

		self.append(name, source, &parsed.program, files)?;
		self.visiting.remove(name);
		let exports = record
			.exported_bindings
			.keys()
			.map(ToString::to_string)
			.collect();

		self.exports.insert(name.into(), exports);
		Ok(())
	}

	/// import 文と export の接頭辞だけを除き、その他のコードやライセンス表記を保つ。
	fn append(
		&mut self,
		name: &str,
		source: &str,
		program: &Program<'_>,
		files: &BTreeMap<String, String>,
	) -> Result<(), Diagnostics> {
		let semantic = SemanticBuilder::new()
			.with_check_syntax_error(true)
			.build(program);

		if let Some(issue) = semantic.diagnostics.first() {
			return Err(error(name, &issue.message));
		}

		let scoping = semantic.semantic.scoping();
		self.globals.extend(
			scoping
				.root_unresolved_references()
				.keys()
				.map(ToString::to_string),
		);
		let mut body = String::new();
		let mut offset = 0;

		for statement in &program.body {
			let end = match statement {
				Statement::ImportDeclaration(import) => {
					if !self.include(name, import, files)? {
						continue;
					}

					import.span.end
				}
				Statement::ExportDeclaration(export) if name != ENTRY => {
					export.declaration.span().start
				}
				Statement::ExportDeclaration(_) => continue,
				other if other.is_module_declaration() => {
					return Err(error(name, "Use direct declarations for Web host exports"));
				}
				_ => continue,
			};

			body.push_str(&source[offset..statement.span().start as usize]);
			offset = end as usize;
		}

		body.push_str(&source[offset..]);
		self.body.push_str(&body);
		self.body.push_str("\n;\n");
		Ok(())
	}

	/// 対象は同じ場所の名前付き import だけ。ファイル名は配布一覧からしか解決しない。
	fn include(
		&mut self,
		name: &str,
		import: &ImportDeclaration<'_>,
		files: &BTreeMap<String, String>,
	) -> Result<bool, Diagnostics> {
		let sibling = import
			.source
			.value
			.as_str()
			.and_then(|s| s.strip_prefix("./"))
			.ok_or_else(|| error(name, "Expected a Web host sibling"))?;

		// 起動時に先に使う二つのモジュールはブラウザが共有する。
		if matches!(sibling, "diagnostics.js" | "engine.js") {
			if !files.contains_key(sibling) {
				return Err(error(sibling, "Missing shared Web host file"));
			}

			return Ok(false);
		}

		self.visit(sibling, files)?;

		for specifier in import.specifiers.iter().flatten() {
			let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier else {
				return Err(error(name, "Use named imports for the Web host"));
			};

			let imported = module::name_of(&named.imported);

			if imported != named.local.name.as_str() || !self.exports[sibling].contains(&imported) {
				return Err(error(
					name,
					&format!("Expected a matching export for {imported} in {sibling}"),
				));
			}
		}

		Ok(true)
	}

	/// 別の部品で同名の宣言がある場合と、大域変数が別の部品のローカルに隠れる場合を拒む。
	fn check_scope(&self) -> Result<(), Diagnostics> {
		let allocator = Allocator::default();
		let parsed = Parser::new(&allocator, &self.body, SourceType::mjs()).parse();
		if let Some(issue) = parsed.diagnostics.first() {
			return Err(error(ENTRY, &issue.message));
		}

		let result = SemanticBuilder::new()
			.with_check_syntax_error(true)
			.build(&parsed.program);

		if let Some(issue) = result.diagnostics.first() {
			return Err(error(ENTRY, &issue.message));
		}

		let scoping = result.semantic.scoping();

		for (name, &symbol) in scoping.get_bindings(scoping.root_scope_id()) {
			if self.globals.contains(name.as_str()) {
				return Err(error(ENTRY, &format!("Web host shadows global {name}")));
			}

			// var は同じスコープの二度目の宣言が構文エラーにならない。
			if !scoping.symbol_redeclarations(symbol).is_empty() {
				return Err(error(ENTRY, &format!("Duplicate Web host binding {name}")));
			}
		}

		Ok(())
	}
}

/// モジュール名と原因をビルド側へ返す。
fn error(name: &str, reason: &str) -> Diagnostics {
	Diagnostics(vec![diagnostics::whole_file(name, reason)])
}
