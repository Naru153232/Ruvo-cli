//! ES モジュールを Engine が読む「関数本体」へ書き換える。
//!
//! JavaScriptCore の公開 API は ES モジュールを読めないため、全ホストで
//! `__import(id)` / `__export(getters)` / `__exportStar(namespace)` を使う形にする。
//! 先頭行に export と import をまとめ、元の文は改行数を保って消すので、
//! ソースマップの行はそのまま使える。変換が使う名前は利用者の名前と重ならない物を選び、
//! 直下の宣言が Engine の引数と同じ名前なら、宣言の側を別の名前にする。

use std::collections::{HashMap, HashSet};

use oxc::allocator::Allocator;
use oxc::ast::ast::{
	ExportDefaultDeclarationKind, ExportFromDeclaration, ExportNamedDeclaration, ImportDeclaration,
	ImportDeclarationSpecifier, ModuleExportName, Statement,
};
use oxc::ast_visit::Visit;
use oxc::parser::Parser;
use oxc::semantic::{Scoping, SemanticBuilder, SymbolId};
use oxc::span::{SourceType, Span};

use crate::references::References;

/// Engine がモジュールの関数に渡す引数の名前。関数の直下では宣言し直せない。
const PARAMETERS: [&str; 4] = ["__import", "__export", "__exportStar", "__importAsync"];

/// 生成済みの ES モジュール `code` を関数本体に変換する。
pub(crate) fn to_function_body(code: &str) -> String {
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, code, SourceType::mjs()).parse();

	assert!(
		parsed.diagnostics.is_empty(),
		"generated code does not parse: {code}"
	);
	let program = parsed.program;
	let scoping = SemanticBuilder::new()
		.build(&program)
		.semantic
		.into_scoping();

	let mut body = Body::new(&scoping);

	// `export { a }` が import より前にあってもよいように、依存と束縛を先に集める。
	for statement in &program.body {
		body.dependency(code, statement);
	}

	for statement in &program.body {
		body.statement(code, statement);
	}

	let mut references = References {
		scoping: &scoping,
		bindings: &body.bindings,
		callees: HashSet::new(),
		edits: Vec::new(),
	};

	references.visit_program(&program);
	let mut edits = references.edits;

	edits.append(&mut body.edits);
	format!("{}{}", body.prelude(), apply(code, edits))
}

/// 置換を後ろから適用する。
fn apply(code: &str, mut edits: Vec<(Span, String)>) -> String {
	edits.sort_by_key(|(span, _)| (span.start, span.end));
	let mut result = code.to_string();

	for (span, text) in edits.into_iter().rev() {
		result.replace_range(span.start as usize..span.end as usize, &text);
	}

	result
}

/// JavaScript の文字列リテラルにする。
pub(crate) fn quote(text: &str) -> String {
	let escaped = text
		.replace('\\', "\\\\")
		.replace('"', "\\\"")
		.replace('\n', "\\n")
		.replace('\r', "\\r")
		.replace('\u{2028}', "\\u2028")
		.replace('\u{2029}', "\\u2029");

	format!("\"{escaped}\"")
}

/// `object` のプロパティ `name` を参照する式。
fn member(object: &str, name: &str) -> String {
	let plain = !name.is_empty()
		&& !name.starts_with(|c: char| c.is_ascii_digit())
		&& name
			.chars()
			.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');

	if plain {
		format!("{object}.{name}")
	} else {
		format!("{object}[{}]", quote(name))
	}
}

/// 依存先の id と、`barrel` が付けた「依存先での名前」を分ける。
fn source_of(text: &str) -> (&str, Option<&str>) {
	match text.split_once(crate::barrel::MARK) {
		Some((id, name)) => (id, Some(name)),
		None => (text, None),
	}
}

/// import / export の名前。
pub(crate) fn name_of(name: &ModuleExportName) -> String {
	match name {
		ModuleExportName::IdentifierName(name) => name.name.to_string(),
		ModuleExportName::IdentifierReference(name) => name.name.to_string(),
		ModuleExportName::StringLiteral(name) => name.value.as_str().unwrap_or_default().into(),
	}
}

/// `prefix` で始まり、`taken` のどの名前の先頭とも重ならない名前を作る。
fn unused(prefix: &str, taken: &HashSet<&str>) -> String {
	let mut name = prefix.to_string();

	while taken.iter().any(|other| other.starts_with(&name)) {
		name.push('_');
	}

	name
}

/// モジュール直下の文から集めた内容。
struct Body {
	/// `(公開名, 値を返す式)`。
	exports: Vec<(String, String)>,
	/// 先頭に置く `__import` と `__exportStar` の文。依存を書いた順に並ぶ。
	imports: Vec<String>,
	/// 取り込んだ束縛と名前を変える宣言から、書き換え先を引く表。
	bindings: HashMap<SymbolId, String>,
	/// ローカル名から書き換え先を引く表(`export { a }` 用)。
	imported: HashMap<String, String>,
	edits: Vec<(Span, String)>,
	count: usize,
	/// 取り込み先の変数名の、番号より前の部分。
	prefix: String,
	/// 名前のない default export を入れる変数名。
	default: String,
}

impl Body {
	/// ファイルが使う名前を調べ、生成する名前と、名前を変える宣言を決める。
	fn new(scoping: &Scoping) -> Self {
		let mut taken: HashSet<&str> = scoping.symbol_names().collect();

		taken.extend(
			(scoping.root_unresolved_references().keys())
				.map(|name| name.as_str())
				.filter(|name| !PARAMETERS.contains(name)),
		);

		let mut bindings = HashMap::new();
		let mut imported = HashMap::new();

		for name in PARAMETERS {
			if let Some(symbol) = scoping.get_root_binding(name.into()) {
				let renamed = unused(&format!("__own{name}"), &taken);

				bindings.insert(symbol, renamed.clone());
				imported.insert(name.to_string(), renamed);
			}
		}

		Body {
			exports: Vec::new(),
			imports: Vec::new(),
			bindings,
			imported,
			edits: Vec::new(),
			count: 0,
			prefix: unused("__m", &taken),
			default: unused("__default", &taken),
		}
	}

	/// 直下の名前 `local` の値を読む式。
	fn value(&self, local: String) -> String {
		self.imported.get(&local).cloned().unwrap_or(local)
	}

	/// 次の取り込み先の変数名。
	fn variable(&mut self) -> String {
		self.count += 1;
		format!("{}{}", self.prefix, self.count - 1)
	}

	/// 文を消す。行番号がずれないよう改行は残す。
	fn remove(&mut self, code: &str, span: Span) {
		let text = &code[span.start as usize..span.end as usize];

		self.edits
			.push((span, "\n".repeat(text.matches('\n').count())));
	}

	/// 文の先頭にある `prefix` を `replacement` に置き換える。
	fn replace_prefix(&mut self, code: &str, span: Span, prefix: &str, replacement: &str) {
		assert!(
			code[span.start as usize..].starts_with(prefix),
			"unexpected generated code"
		);
		let end = span.start + prefix.len() as u32;

		self.edits
			.push((Span::new(span.start, end), replacement.to_string()));
	}

	/// ほかのモジュールを読む文を一つ処理する。書いた順に評価するよう、上から順に呼ぶ。
	fn dependency(&mut self, code: &str, statement: &Statement) {
		match statement {
			Statement::ImportDeclaration(import) => {
				self.import(import);
				self.remove(code, import.span);
			}
			Statement::ExportFromDeclaration(export) => {
				self.reexport(export);
				self.remove(code, export.span);
			}
			Statement::ExportAllDeclaration(export) => {
				let variable = self.variable();
				let id = quote(export.source.value.as_str().unwrap_or_default());

				self.imports
					.push(format!("const {variable} = __import({id});"));

				match &export.exported {
					Some(name) => self.exports.push((name_of(name), variable)),
					// 循環する依存が次の評価中に読めるよう、取り込んだらすぐに公開する。
					None => self.imports.push(format!("__exportStar({variable});")),
				}

				self.remove(code, export.span);
			}
			_ => {}
		}
	}

	/// このモジュールの値を公開する文を一つ処理する。
	fn statement(&mut self, code: &str, statement: &Statement) {
		match statement {
			Statement::ExportDeclaration(export) => {
				for name in declared_names(&export.declaration) {
					self.exports.push((name.clone(), self.value(name)));
				}

				self.replace_prefix(code, export.span, "export ", "");
			}
			Statement::ExportDefaultDeclaration(export) => {
				let name = match &export.declaration {
					ExportDefaultDeclarationKind::FunctionDeclaration(f) => f.id.as_ref(),
					ExportDefaultDeclarationKind::ClassDeclaration(c) => c.id.as_ref(),
					_ => None,
				};
				let (value, prefix) = match name {
					Some(id) => (self.value(id.name.to_string()), String::new()),
					None => (self.default.clone(), format!("const {} = ", self.default)),
				};

				self.replace_prefix(code, export.span, "export default ", &prefix);

				if name.is_none() {
					self.edits
						.push((Span::empty(export.span.end), ";".to_string()));
				}

				self.exports.push(("default".to_string(), value));
			}
			Statement::ExportNamedDeclaration(export) => {
				self.local_exports(export);
				self.remove(code, export.span);
			}
			_ => {}
		}
	}

	/// `import` 文の束縛を登録する。
	fn import(&mut self, import: &ImportDeclaration) {
		let (id, renamed) = source_of(import.source.value.as_str().unwrap_or_default());
		let id = quote(id);
		let specifiers: Vec<_> = import.specifiers.iter().flatten().collect();

		if specifiers.is_empty() {
			self.imports.push(format!("__import({id});"));
			return;
		}

		let variable = self.variable();

		self.imports
			.push(format!("const {variable} = __import({id});"));

		for specifier in specifiers {
			let (local, target) = match specifier {
				ImportDeclarationSpecifier::ImportSpecifier(named) => {
					let name = name_of(&named.imported);

					(&named.local, member(&variable, renamed.unwrap_or(&name)))
				}
				ImportDeclarationSpecifier::ImportDefaultSpecifier(default) => (
					&default.local,
					member(&variable, renamed.unwrap_or("default")),
				),
				ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) => {
					(&namespace.local, variable.clone())
				}
			};

			self.bindings.insert(local.symbol_id(), target.clone());
			self.imported.insert(local.name.to_string(), target);
		}
	}

	/// `export { a, b as c }` を公開一覧に加える。
	fn local_exports(&mut self, export: &ExportNamedDeclaration) {
		for specifier in &export.specifiers {
			let local = name_of(&specifier.local);
			let value = self.value(local);

			self.exports.push((name_of(&specifier.exported), value));
		}
	}

	/// `export { a } from "x"` を取り込みと公開にする。
	fn reexport(&mut self, export: &ExportFromDeclaration) {
		let variable = self.variable();
		let (id, renamed) = source_of(export.source.value.as_str().unwrap_or_default());
		let id = quote(id);

		self.imports
			.push(format!("const {variable} = __import({id});"));

		for specifier in &export.specifiers {
			let name = name_of(&specifier.local);
			let value = member(&variable, renamed.unwrap_or(&name));

			self.exports.push((name_of(&specifier.exported), value));
		}
	}

	/// 1 行目に置く文。循環 import に備え、公開を取り込みより先に行う。
	fn prelude(&self) -> String {
		let mut prelude = String::new();

		if !self.exports.is_empty() {
			let getters: Vec<String> = (self.exports.iter())
				.map(|(name, value)| format!("{}: () => {value}", quote(name)))
				.collect();

			prelude.push_str(&format!("__export({{ {} }});", getters.join(", ")));
		}

		prelude.extend(self.imports.iter().map(String::as_str));
		prelude
	}
}

/// `export const ...` などが宣言する名前。
pub(crate) fn declared_names(declaration: &oxc::ast::ast::Declaration) -> Vec<String> {
	use oxc::ast::ast::Declaration;

	match declaration {
		Declaration::VariableDeclaration(variables) => (variables.declarations.iter())
			.flat_map(|d| d.id.get_binding_identifiers())
			.map(|id| id.name.to_string())
			.collect(),
		Declaration::FunctionDeclaration(f) => f.id.iter().map(|id| id.name.to_string()).collect(),
		Declaration::ClassDeclaration(c) => c.id.iter().map(|id| id.name.to_string()).collect(),
		_ => Vec::new(),
	}
}
