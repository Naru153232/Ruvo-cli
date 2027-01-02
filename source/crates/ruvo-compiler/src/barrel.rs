//! アイコン集のような npm パッケージから、使う公開名だけを取り込む。
//!
//! - 再公開だけのファイルをたどり、import を定義のあるファイルへ直接向ける。
//! - 一つの大きなファイルに並ぶ定義からは、使うものと、それが参照するものだけを取り出す。
//!
//! どちらも、package.json に `"sideEffects": false` と書かれたパッケージだけを対象にする。
//! 判断できない形があれば分けず、元のファイル全体を読み込む。

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use oxc::allocator::{Allocator, CloneIn, Vec as ArenaVec};
use oxc::ast::ast::{
	BindingIdentifier, Declaration, Expression, IdentifierReference, ImportDeclarationSpecifier,
	ImportOrExportKind, ModuleExportName, Program, Statement, VariableDeclaration,
	VariableDeclarationKind,
};
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc::parser::Parser;
use oxc::semantic::{Scoping, SemanticBuilder, SymbolId};
use oxc::span::{GetSpan, SourceType};
use serde_json::Value;

use crate::module::{declared_names, name_of};
use crate::resolve::{PART, file_of, local_file, resolve};

/// import の指定子と、分けた後の公開名の区切り。ファイル名には使えない文字にする。
pub(crate) const MARK: char = '\0';

/// 再公開をたどる回数の上限。循環する再公開でも止まる。
const MAX_DEPTH: usize = 16;

/// これより小さいファイルは、定義を取り出さずに全体を読み込む。
const LARGE: usize = 32 * 1024;

/// 今回はまとめて読み込んだ npm の公開名。対象の変化で分割が可能になる場合もある。
pub(crate) struct Unsplit {
	pub id: String,
	pub names: Vec<String>,
	/// 名前空間の参照は、使う名前をすべて分けられる場合だけ書き換える。
	pub namespace: bool,
}

impl Unsplit {
	/// 同じファイルに解決された場合も、今回の内容で分割の要否を調べ直す。
	pub fn unchanged(&self, sources: &Sources) -> bool {
		let can_split = |name: &String| trace(sources, &self.id, name).is_some();

		if self.namespace {
			!self.names.iter().all(can_split)
		} else {
			!self.names.iter().any(can_split)
		}
	}
}

/// 公開名の定義がある場所。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Target {
	pub id: String,
	/// そのモジュールでの公開名。
	pub name: String,
}

/// 公開名を探した結果。
enum Search {
	Found(Target),
	Missing,
	/// 副作用や未対応の形があり、公開名の有無を決められない。
	Unknown,
}

/// 公開名の値の出どころ。
enum Export {
	/// このファイルの直下の束縛。
	Local(String),
	/// 別のファイルの公開名。
	From { specifier: String, name: String },
	/// 名前空間や名前のない値。ファイル全体が必要になる。
	Whole,
}

/// ファイル直下の文。
struct Part {
	start: usize,
	end: usize,
	/// ほかの定義と一緒に、いくつものモジュールへ写してよいか。
	is_shared: bool,
	/// 文自体が公開する名前。
	exported: Vec<String>,
	/// 参照する、直下の文の番号。
	uses: BTreeSet<usize>,
}

/// 1 ファイルの公開名と、直下の文。
struct Surface {
	source: String,
	exports: HashMap<String, Export>,
	/// `export * from` の指定子。
	stars: Vec<String>,
	parts: Vec<Part>,
	/// 直下の束縛と、それを宣言する文の番号。
	bindings: HashMap<String, usize>,
	/// 定義を取り出せる形か。代入や呼び出しの文が直下にあれば取り出さない。
	is_divisible: bool,
}

/// npm パッケージの中のファイルか。
pub(crate) fn is_package(id: &str) -> bool {
	id.starts_with("node_modules/") || id.contains("/node_modules/")
}

/// `importer` に書かれた `specifier` の公開名 `name` を、定義のあるモジュールに解決する。
pub(crate) fn locate(
	sources: &Sources,
	importer: &str,
	specifier: &str,
	name: &str,
) -> Result<Target, String> {
	let id = resolve(&sources.root, importer, specifier)?;

	Ok(trace(sources, &id, name).unwrap_or(Target {
		id,
		name: name.to_string(),
	}))
}

/// `id` の公開名をたどる。元のモジュールを読み込むしかなければ None。
fn trace(sources: &Sources, id: &str, name: &str) -> Option<Target> {
	match find(sources, id, name, 0) {
		Search::Found(target) if target.id != id => Some(target),
		_ => None,
	}
}

/// 定義のある場所まで再公開をたどる。
fn find(sources: &Sources, id: &str, name: &str, depth: usize) -> Search {
	let is_open =
		depth < MAX_DEPTH && is_package(id) && is_script(id) && is_pure(&sources.root, id);

	if !is_open {
		return Search::Unknown;
	}

	let Some(surface) = sources.load(id) else {
		return Search::Unknown;
	};

	match surface.exports.get(name) {
		Some(Export::Local(binding)) => {
			let is_name = name
				.chars()
				.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
			let divided = is_name
				&& name != "default"
				&& surface.source.len() >= LARGE
				&& surface.closure(binding).is_some();

			return Search::Found(Target {
				id: if divided {
					format!("{id}{PART}{name}")
				} else {
					id.to_string()
				},
				name: name.to_string(),
			});
		}
		Some(Export::Whole) => {
			return Search::Found(Target {
				id: id.to_string(),
				name: name.to_string(),
			});
		}
		Some(Export::From { specifier, name }) => {
			let Ok(next) = resolve(&sources.root, id, specifier) else {
				return Search::Unknown;
			};

			return match find(sources, &next, name, depth + 1) {
				Search::Found(target) => Search::Found(target),
				Search::Missing => Search::Unknown,
				// 中を調べられなくても、名前を書いた再公開の行き先は決まっている。
				Search::Unknown => Search::Found(Target {
					id: next,
					name: name.clone(),
				}),
			};
		}
		None => {}
	}

	// `export *` は default を含まない。
	if name == "default" {
		return Search::Missing;
	}

	for specifier in &surface.stars {
		let Ok(next) = resolve(&sources.root, id, specifier) else {
			return Search::Unknown;
		};

		match find(sources, &next, name, depth + 1) {
			Search::Missing => {}
			found => return found,
		}
	}

	Search::Missing
}

/// 変換できるスクリプトか。
fn is_script(id: &str) -> bool {
	SourceType::from_path(id).is_ok()
}

/// 読み込むだけでは何も起きないと、パッケージが宣言しているか。
/// 近い package.json から調べ、`sideEffects` を書いた最初のものに従う。
fn is_pure(root: &Path, id: &str) -> bool {
	let mut folder = id;

	while let Some((parent, _)) = folder.rsplit_once('/') {
		folder = parent;

		if folder.ends_with("node_modules") {
			return false;
		}

		let Ok(path) = local_file(root, &format!("{folder}/package.json")) else {
			continue;
		};
		let manifest = fs::read_to_string(path)
			.ok()
			.and_then(|text| serde_json::from_str::<Value>(&text).ok());

		if let Some(value) = manifest.as_ref().and_then(|value| value.get("sideEffects")) {
			return value == &Value::Bool(false);
		}
	}

	false
}

/// 一つのファイルは並列変換中も最初の一度だけ解析する。ほかのファイルとは待ち合わせない。
type Parsed = Arc<OnceLock<Option<Arc<Surface>>>>;

/// 1 回の全変換または差分変換にだけ属する。終了時はエラーの場合もソースを手放す。
pub(crate) struct Sources {
	pub root: PathBuf,
	files: Mutex<HashMap<PathBuf, Parsed>>,
}

impl Sources {
	/// 前回と更新時刻・長さが同じでも、新しい変換では必ず読み直す。
	pub fn new(root: &Path) -> Self {
		Self {
			root: root.to_owned(),
			files: Mutex::default(),
		}
	}

	/// ソースを共有する単位は、同じプロジェクトの同じファイル。
	fn load(&self, id: &str) -> Option<Arc<Surface>> {
		let path = local_file(&self.root, id).ok()?;
		let cell = self
			.files
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.entry(path.clone())
			.or_default()
			.clone();

		cell.get_or_init(|| {
			let source = fs::read_to_string(&path).ok()?;

			Surface::parse(id, source).map(Arc::new)
		})
		.clone()
	}

	/// 分割時と同じ名前から再公開をたどり、ファイルとその中で読む公開名を照合する。
	pub fn same_target(&self, importer: &str, import: &crate::script::Import) -> bool {
		if let Some((from, name)) = import.specifier.split_once(MARK) {
			return locate(self, importer, from, name).is_ok_and(|target| {
				target.id == import.id && Some(target.name.as_str()) == import.exported.as_deref()
			});
		}

		resolve(&self.root, importer, &import.specifier).is_ok_and(|target| target == import.id)
	}
}

/// 公開名を一つだけ取り出したモジュールのソース。通常の id なら None。
pub(crate) fn part(sources: &Sources, id: &str) -> Option<String> {
	let (_, name) = id.split_once(PART)?;
	let surface = sources.load(file_of(id))?;
	let Export::Local(binding) = surface.exports.get(name)? else {
		return None;
	};
	let used = surface.closure(binding)?;
	let mut text = String::new();
	let mut is_exported = false;

	for index in used {
		let part = &surface.parts[index];

		text.push_str(&surface.source[part.start..part.end]);
		text.push('\n');
		is_exported |= part.exported.iter().any(|exported| exported == name);
	}

	if !is_exported {
		text.push_str(&format!("export {{ {binding} as {name} }};\n"));
	}

	Some(text)
}

impl Surface {
	/// ES モジュールの公開名と直下の文を集める。CommonJS と構文エラーは None。
	fn parse(id: &str, source: String) -> Option<Self> {
		let reader = Reader::read(id, &source)?;
		let Reader {
			parts,
			mut exports,
			stars,
			bindings,
			imports,
			is_divisible,
			..
		} = reader;

		// `import` した名前を別の文で公開していれば、取り込み元をたどれるようにする。
		for export in exports.values_mut() {
			if let Export::Local(name) = export
				&& let Some(source) = imports.get(name)
			{
				*export = match source {
					Some((specifier, name)) => Export::From {
						specifier: specifier.clone(),
						name: name.clone(),
					},
					None => Export::Whole,
				};
			}
		}

		Some(Surface {
			source,
			exports,
			stars,
			parts,
			bindings,
			is_divisible,
		})
	}

	/// `binding` の定義に必要な文の番号を、書かれた順に返す。取り出せなければ None。
	fn closure(&self, binding: &str) -> Option<BTreeSet<usize>> {
		let target = *self.bindings.get(binding)?;
		let mut found = BTreeSet::from([target]);
		let mut pending = vec![target];

		// 公開する値自身も別の公開名や import() から読まれる。可変値の写しを作らない。
		if !self.is_divisible || !self.parts[target].is_shared {
			return None;
		}

		while let Some(index) = pending.pop() {
			for used in &self.parts[index].uses {
				if !found.insert(*used) {
					continue;
				}

				// 状態や識別子を持つ値を写すと、モジュールごとに別の値になってしまう。
				if !self.parts[*used].is_shared {
					return None;
				}

				pending.push(*used);
			}
		}

		Some(found)
	}
}

/// 直下の文から集めている途中の内容。
struct Reader {
	parts: Vec<Part>,
	exports: HashMap<String, Export>,
	stars: Vec<String>,
	bindings: HashMap<String, usize>,
	symbols: HashMap<SymbolId, usize>,
	/// 取り込んだ名前と、その指定子と公開名。名前空間なら None。
	imports: HashMap<String, Option<(String, String)>>,
	is_divisible: bool,
}

impl Default for Reader {
	/// 取り出せない文が見つかるまでは、取り出せるとみなす。
	fn default() -> Self {
		Reader {
			parts: Vec::new(),
			exports: HashMap::new(),
			stars: Vec::new(),
			bindings: HashMap::new(),
			symbols: HashMap::new(),
			imports: HashMap::new(),
			is_divisible: true,
		}
	}
}

impl Reader {
	/// ソースを解析し、直下の文を順に調べる。
	fn read(id: &str, source: &str) -> Option<Self> {
		let allocator = Allocator::default();
		let source_type = crate::resolve::source_type(id).ok()?;
		let parsed = Parser::new(&allocator, source, source_type).parse();
		let is_module = (parsed.program.body.iter()).any(Statement::is_module_declaration);

		if !parsed.diagnostics.is_empty() || !is_module {
			return None;
		}

		let program = parsed.program;
		let scoping = SemanticBuilder::new()
			.build(&program)
			.semantic
			.into_scoping();
		let mut reader = Reader::default();

		for (index, statement) in program.body.iter().enumerate() {
			reader.statement(index, statement);
		}

		let mut uses = Uses {
			scoping: &scoping,
			symbols: &reader.symbols,
			found: BTreeSet::new(),
		};

		for (part, statement) in reader.parts.iter_mut().zip(&program.body) {
			uses.visit_statement(statement);
			part.uses = std::mem::take(&mut uses.found);
		}

		Some(reader)
	}

	/// 一つの文を調べる。
	fn statement(&mut self, index: usize, statement: &Statement) {
		let span = statement.span();
		let mut is_shared = false;
		let mut exported = Vec::new();

		match statement {
			Statement::ImportDeclaration(import) => {
				let source = import.source.value.as_str().unwrap_or_default();

				is_shared = true;

				for specifier in import.specifiers.iter().flatten() {
					let (local, name) = match specifier {
						ImportDeclarationSpecifier::ImportSpecifier(named) => {
							(&named.local, Some(name_of(&named.imported)))
						}
						ImportDeclarationSpecifier::ImportDefaultSpecifier(default) => {
							(&default.local, Some("default".to_string()))
						}
						ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) => {
							(&namespace.local, None)
						}
					};

					self.symbols.insert(local.symbol_id(), index);
					self.bindings.insert(local.name.to_string(), index);
					self.imports.insert(
						local.name.to_string(),
						name.map(|name| (source.to_string(), name)),
					);
				}
			}
			Statement::FunctionDeclaration(function) => {
				is_shared = true;

				if let Some(id) = &function.id {
					self.symbols.insert(id.symbol_id(), index);
					self.bindings.insert(id.name.to_string(), index);
				}
			}
			Statement::VariableDeclaration(variables) => {
				is_shared = self.variables(index, variables);
			}
			Statement::ExportDeclaration(export) => {
				exported = declared_names(&export.declaration);

				for name in &exported {
					self.exports
						.insert(name.clone(), Export::Local(name.clone()));
				}

				match &export.declaration {
					Declaration::FunctionDeclaration(function) => {
						is_shared = true;

						if let Some(id) = &function.id {
							self.symbols.insert(id.symbol_id(), index);
							self.bindings.insert(id.name.to_string(), index);
						}
					}
					Declaration::VariableDeclaration(variables) => {
						is_shared = self.variables(index, variables);
					}
					_ => self.is_divisible = false,
				}
			}
			Statement::ExportNamedDeclaration(export) => {
				for specifier in &export.specifiers {
					self.exports.insert(
						name_of(&specifier.exported),
						Export::Local(name_of(&specifier.local)),
					);
				}
			}
			Statement::ExportFromDeclaration(export) => {
				let source = export.source.value.as_str().unwrap_or_default();

				for specifier in &export.specifiers {
					self.exports.insert(
						name_of(&specifier.exported),
						Export::From {
							specifier: source.to_string(),
							name: name_of(&specifier.local),
						},
					);
				}
			}
			Statement::ExportAllDeclaration(export) => match &export.exported {
				Some(name) => {
					self.exports.insert(name_of(name), Export::Whole);
				}
				None => {
					let source = export.source.value.as_str().unwrap_or_default();

					self.stars.push(source.to_string());
				}
			},
			Statement::ExportDefaultDeclaration(_) => {
				self.exports.insert("default".to_string(), Export::Whole);
			}
			Statement::EmptyStatement(_) => {}
			_ => self.is_divisible = false,
		}

		self.parts.push(Part {
			start: span.start as usize,
			end: span.end as usize,
			is_shared,
			exported,
			uses: BTreeSet::new(),
		});
	}

	/// 変数の宣言を登録し、写してもよい値だけかを返す。
	fn variables(&mut self, index: usize, variables: &VariableDeclaration) -> bool {
		for id in (variables.declarations.iter()).flat_map(|d| d.id.get_binding_identifiers()) {
			self.symbols.insert(id.symbol_id(), index);
			self.bindings.insert(id.name.to_string(), index);
		}

		let is_const = variables.kind == VariableDeclarationKind::Const;

		variables
			.declarations
			.iter()
			.all(|d| d.init.as_ref().is_some_and(|init| is_plain(init, is_const)))
	}
}

/// const の配列やオブジェクトも要素を変更できるため、内容によらず元のモジュールで共有する。
fn is_plain(expression: &Expression, is_const: bool) -> bool {
	is_const
		&& matches!(
			expression,
			Expression::ArrowFunctionExpression(_)
				| Expression::FunctionExpression(_)
				| Expression::StringLiteral(_)
				| Expression::NumericLiteral(_)
				| Expression::BooleanLiteral(_)
				| Expression::NullLiteral(_)
		)
}

/// 直下の束縛への参照を集める。
struct Uses<'s> {
	scoping: &'s Scoping,
	symbols: &'s HashMap<SymbolId, usize>,
	found: BTreeSet<usize>,
}

impl<'a> Visit<'a> for Uses<'_> {
	/// 引数や内側の変数は、番号が違うので数えない。
	fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
		let symbol = identifier
			.reference_id
			.get()
			.and_then(|reference| self.scoping.get_reference(reference).symbol_id());

		if let Some(index) = symbol.and_then(|symbol| self.symbols.get(&symbol)) {
			self.found.insert(*index);
		}
	}
}

/// 名前付きの import と再公開を、定義のあるファイルごとの文に分ける。
/// 分けた文の指定子は `元の指定子 + MARK + 公開名` とし、行き先は後の解決に任せる。
pub(crate) fn split_imports<'a>(
	allocator: &'a Allocator,
	sources: &Sources,
	id: &str,
	program: &mut Program<'a>,
) -> Vec<Unsplit> {
	let mut unsplit = Vec::new();

	// SDK はプロジェクトの外にある。
	if sources.root.as_os_str().is_empty() {
		return unsplit;
	}

	name_namespaces(allocator, sources, id, program, &mut unsplit);

	let body = ArenaVec::with_capacity_in(program.body.len(), &allocator);

	for statement in std::mem::replace(&mut program.body, body) {
		let names = divisible_names(sources, id, &statement, &mut unsplit);

		if names.is_empty() {
			program.body.push(statement);
			continue;
		}

		for name in &names {
			program.body.push(only(allocator, &statement, name));
		}

		if let Some(rest) = without(allocator, &statement, &names) {
			program.body.push(rest);
		}
	}

	unsplit
}

/// `import * as ns` のうち `ns.名前` の形でしか使わないものを、名前付きの import にする。
/// 分けられるパッケージだけを対象にして、使う公開名の定義だけを読み込めるようにする。
fn name_namespaces<'a>(
	allocator: &'a Allocator,
	sources: &Sources,
	id: &str,
	program: &mut Program<'a>,
	unsplit: &mut Vec<Unsplit>,
) {
	let has_namespace = program.body.iter().any(|statement| {
		matches!(statement, Statement::ImportDeclaration(import)
		if import.specifiers.iter().flatten().any(|specifier| {
			matches!(specifier, ImportDeclarationSpecifier::ImportNamespaceSpecifier(_))
		}))
	});

	if !has_namespace {
		return;
	}

	let scoping = SemanticBuilder::new()
		.build(program)
		.semantic
		.into_scoping();
	let mut members = Members {
		scoping: &scoping,
		found: HashMap::new(),
	};

	members.visit_program(program);

	let builder = AstBuilder::new(allocator);
	let mut renames = HashMap::new();

	for (index, statement) in program.body.iter_mut().enumerate() {
		let Statement::ImportDeclaration(import) = statement else {
			continue;
		};

		if import.with_clause.is_some() {
			continue;
		}

		let source = import.source.value.as_str().unwrap_or_default();
		let Ok(target) = resolve(&sources.root, id, source) else {
			continue;
		};
		let Some([ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace)]) =
			import.specifiers.as_ref().map(|items| items.as_slice())
		else {
			continue;
		};
		let symbol = namespace.local.symbol_id();
		let Some((names, count)) = members.found.get(&symbol) else {
			continue;
		};

		// 値として渡すなど、ほかの使い方があれば全体が必要になる。
		if scoping.get_resolved_references(symbol).count() != *count || !is_package(&target) {
			continue;
		}

		if !names
			.iter()
			.all(|name| trace(sources, &target, name).is_some())
		{
			unsplit.push(Unsplit {
				id: target,
				names: names.iter().cloned().collect(),
				namespace: true,
			});
			continue;
		}

		let span = namespace.span;
		let mut specifiers = ArenaVec::with_capacity_in(names.len(), &allocator);

		for name in names {
			let local: &'a str = allocator.alloc_str(&format!("__ns{index}_{name}"));

			renames.insert((symbol, name.clone()), local);
			specifiers.push(ImportDeclarationSpecifier::new_import_specifier(
				span,
				ModuleExportName::new_identifier_name(
					span,
					allocator.alloc_str(name) as &str,
					&builder,
				),
				BindingIdentifier::new(span, local, &builder),
				ImportOrExportKind::Value,
				&builder,
			));
		}

		import.specifiers = Some(specifiers);
	}

	if !renames.is_empty() {
		Rename {
			builder,
			scoping: &scoping,
			renames,
		}
		.visit_program(program);
	}
}

/// 式の `ns.名前` が指す束縛と名前。
fn member_of<'n>(scoping: &Scoping, expression: &'n Expression) -> Option<(SymbolId, &'n str)> {
	let Expression::StaticMemberExpression(member) = expression else {
		return None;
	};
	let Expression::Identifier(object) = &member.object else {
		return None;
	};
	let symbol = scoping
		.get_reference(object.reference_id.get()?)
		.symbol_id()?;

	Some((symbol, member.property.name.as_str()))
}

/// 束縛ごとに、読んでいる名前と回数を数える。
struct Members<'s> {
	scoping: &'s Scoping,
	found: HashMap<SymbolId, (BTreeSet<String>, usize)>,
}

impl<'a> Visit<'a> for Members<'_> {
	/// 値を読む `ns.名前` だけを数える。代入先はこの式にならないので、回数が合わなくなる。
	fn visit_expression(&mut self, expression: &Expression<'a>) {
		if let Some((symbol, name)) = member_of(self.scoping, expression) {
			let (names, count) = self.found.entry(symbol).or_default();

			names.insert(name.to_string());
			*count += 1;
		}

		walk::walk_expression(self, expression);
	}
}

/// `ns.名前` を、名前付きで取り込んだ束縛に置き換える。
struct Rename<'a, 's> {
	builder: AstBuilder<'a>,
	scoping: &'s Scoping,
	renames: HashMap<(SymbolId, String), &'a str>,
}

impl<'a> VisitMut<'a> for Rename<'a, '_> {
	/// 置き換える対象でなければ、内側を調べる。
	fn visit_expression(&mut self, expression: &mut Expression<'a>) {
		let local = member_of(self.scoping, expression)
			.and_then(|(symbol, name)| self.renames.get(&(symbol, name.to_string())));

		if let Some(local) = local {
			*expression = Expression::new_identifier(expression.span(), *local, &self.builder);
			return;
		}

		walk_mut::walk_expression(self, expression);
	}
}

/// 文が取り込む公開名のうち、元のファイルを通らずに読み込めるもの。
fn divisible_names(
	sources: &Sources,
	id: &str,
	statement: &Statement,
	unsplit: &mut Vec<Unsplit>,
) -> Vec<String> {
	let (source, names): (_, Vec<String>) = match statement {
		Statement::ImportDeclaration(import) if import.with_clause.is_none() => {
			let names = (import.specifiers.iter().flatten())
				.map(imported_name)
				.collect::<Option<_>>();

			(&import.source, names.unwrap_or_default())
		}
		Statement::ExportFromDeclaration(export) => (
			&export.source,
			(export.specifiers.iter())
				.map(|specifier| name_of(&specifier.local))
				.collect(),
		),
		_ => return Vec::new(),
	};
	let source = source.value.as_str().unwrap_or_default();
	let Ok(target) = resolve(&sources.root, id, source) else {
		return Vec::new();
	};

	if !is_package(&target) || !is_script(&target) {
		return Vec::new();
	}

	let mut found = Vec::new();
	let mut whole = Vec::new();

	for name in names {
		if found.contains(&name) || whole.contains(&name) {
			continue;
		}

		if trace(sources, &target, &name).is_some() {
			found.push(name);
		} else {
			whole.push(name);
		}
	}

	if !whole.is_empty() {
		unsplit.push(Unsplit {
			id: target,
			names: whole,
			namespace: false,
		});
	}

	found
}

/// 取り込む公開名。名前空間なら None。
fn imported_name(specifier: &ImportDeclarationSpecifier) -> Option<String> {
	match specifier {
		ImportDeclarationSpecifier::ImportSpecifier(named) => Some(name_of(&named.imported)),
		ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => Some("default".to_string()),
		ImportDeclarationSpecifier::ImportNamespaceSpecifier(_) => None,
	}
}

/// 公開名 `name` だけを取り込む文。
fn only<'a>(allocator: &'a Allocator, statement: &Statement<'a>, name: &str) -> Statement<'a> {
	let mut statement = statement.clone_in(allocator);

	keep(&mut statement, |found| found == name);

	let source = match &mut statement {
		Statement::ImportDeclaration(import) => &mut import.source,
		Statement::ExportFromDeclaration(export) => &mut export.source,
		_ => return statement,
	};
	let marked = format!("{}{MARK}{name}", source.value.as_str().unwrap_or_default());

	source.value = allocator.alloc_str(&marked).into();
	source.raw = None;
	statement
}

/// `names` を除いて取り込む文。何も残らなければ None。
fn without<'a>(
	allocator: &'a Allocator,
	statement: &Statement<'a>,
	names: &[String],
) -> Option<Statement<'a>> {
	let mut statement = statement.clone_in(allocator);
	let count = keep(&mut statement, |found| {
		!names.iter().any(|name| name == found)
	});

	(count > 0).then_some(statement)
}

/// 条件に合う公開名だけを残し、残った数を返す。
fn keep(statement: &mut Statement, matches: impl Fn(&str) -> bool) -> usize {
	match statement {
		Statement::ImportDeclaration(import) => {
			let Some(specifiers) = &mut import.specifiers else {
				return 0;
			};

			specifiers.retain(|item| imported_name(item).is_some_and(|name| matches(&name)));
			specifiers.len()
		}
		Statement::ExportFromDeclaration(export) => {
			(export.specifiers).retain(|item| matches(&name_of(&item.local)));
			export.specifiers.len()
		}
		_ => 0,
	}
}
