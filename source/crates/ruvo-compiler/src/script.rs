//! TS/TSX/JS/JSX を 1 ファイルずつ Engine 用のコードに変換する。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use oxc::allocator::Allocator;
use oxc::ast::ast::{ImportDeclarationSpecifier, Program, Statement, StringLiteral};
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{TransformOptions, Transformer};

use crate::assets::is_asset;
use crate::css_modules::is_css_module;
use crate::json::is_json;
use crate::resolve::{self, is_css, resolve};
use crate::{Diagnostic, PublicEnv, barrel, diagnostics, keys, module};

pub(crate) struct Import {
	pub specifier: String,
	pub id: String,
	/// 再公開をたどった先で読む名前。同じファイルでも、別の名前なら変換結果が変わる。
	pub exported: Option<Box<str>>,
}

pub(crate) struct Script {
	pub ui: Option<crate::UiCounts>,
	/// `<WidgetElement>` の定義。
	pub widgets: Vec<crate::WidgetDefinition>,
	pub code: String,
	pub map: Option<String>,
	/// 静的な依存、遅延評価する依存の順。CSS も含む。
	pub imports: Vec<Import>,
	/// 公開値を埋め込んだ。保存先に残さない。
	pub uses_public_env: bool,
}

/// entry 以外のモジュールを変換する。
pub(crate) fn compile(root: &Path, id: &str, source: &str) -> Result<Script, Vec<Diagnostic>> {
	compile_as(
		&barrel::Sources::new(root),
		id,
		source,
		false,
		&PublicEnv::new(),
	)
}

/// `entry` は default export がアプリになるモジュール。
pub(crate) fn compile_as(
	sources: &barrel::Sources,
	id: &str,
	original: &str,
	entry: bool,
	env: &PublicEnv,
) -> Result<Script, Vec<Diagnostic>> {
	let root = sources.root.as_path();

	if is_json(id) {
		return crate::json::compile(id, original);
	}

	let allocator = Allocator::default();
	let source_type = SourceType::from_path(resolve::file_of(id))
		.map_err(|e| vec![diagnostics::whole_file(id, e.to_string())])?
		.with_module(true);
	// SDK には印を付けない。
	let marked = if resolve::is_sdk(id) || root.as_os_str().is_empty() {
		keys::Marked::unchanged(original)
	} else {
		keys::mark(id, original, source_type, entry)
	};
	let source = marked.text.as_str();
	// 印を付けた後の位置を、利用者が書いたソースの行と列に戻して診断にする。
	let at = |offset: usize, message: String| -> Diagnostic {
		diagnostics::at(id, original, marked.original(offset), message)
	};

	let fail = |errors: &[OxcDiagnostic]| -> Vec<Diagnostic> {
		errors
			.iter()
			.map(|e| match e.labels.iter().next() {
				Some(label) => at(label.offset() as usize, e.message.to_string()),
				None => diagnostics::whole_file(id, e.message.to_string()),
			})
			.collect()
	};

	let parsed = Parser::new(&allocator, source, source_type).parse();

	if !parsed.diagnostics.is_empty() {
		return Err(fail(&parsed.diagnostics));
	}

	let mut program = parsed.program;

	if barrel::is_package(id) && original.contains("NODE_ENV") {
		crate::environment::prune(&allocator, &mut program);
	}

	let semantic = SemanticBuilder::new()
		.with_check_syntax_error(true)
		.with_enum_eval(true)
		.build(&program);

	if !semantic.diagnostics.is_empty() {
		return Err(fail(&semantic.diagnostics));
	}

	let scoping = semantic.semantic.into_scoping();
	let ui = source_type
		.is_jsx()
		.then(|| crate::ui::count(&program, &scoping));
	let widgets = crate::widgets::find(&program, &scoping);

	if !widgets.errors.is_empty() {
		return Err((widgets.errors.into_iter())
			.map(|(offset, message)| at(offset, message.to_string()))
			.collect());
	}

	// 変換の前に、宣言のない `require` の位置を調べておく。変換は名前の解決結果を消費する。
	let required = crate::commonjs::find(&program, &scoping);
	let globals = crate::globals::find(root, id, &program, &scoping);

	let mut options = TransformOptions::default();

	options.jsx.import_source = Some("ruvo".to_string());
	let transformed = Transformer::new(&allocator, Path::new(id), &options)
		.build_with_scoping(scoping, &mut program);

	if !transformed.diagnostics.is_empty() {
		return Err(fail(&transformed.diagnostics));
	}

	crate::sdk::split_imports(&allocator, &mut program);
	crate::barrel::split_imports(&allocator, sources, id, &mut program);
	// 公開値はアプリ自身のコードだけに入れる。SDK と依存パッケージには渡さない。
	let env = (!barrel::is_package(id) && !root.as_os_str().is_empty()).then_some(env);
	let (mut imports, expressions) = rewrite_imports(
		&allocator,
		sources,
		id,
		&at,
		required.as_ref(),
		env,
		&mut program,
	)?;

	let generated = Codegen::new()
		.with_options(CodegenOptions {
			source_map_path: Some(PathBuf::from(id)),
			..CodegenOptions::default()
		})
		.build(&program);

	let body = module::to_function_body(&generated.code);
	let code = if required.is_some() {
		crate::commonjs::wrap(&body)
	} else {
		body
	};

	let mut prelude = globals.prelude;

	imports.extend(globals.imports);

	if expressions.uses_meta {
		let url = module::quote(&format!("file:///{id}"));

		prelude.push_str(&format!(
			"const {} = {{ url: {url}, env: {{ MODE: \"production\", PROD: true, DEV: false, SSR: false }} }};",
			crate::expressions::META,
		));
	}

	Ok(Script {
		ui,
		widgets: widgets.widgets,
		code: prelude + &code,
		map: generated.map.map(|map| map.to_json_string()),
		imports,
		uses_public_env: expressions.uses_public_env,
	})
}

/// import の指定子を解決先の id に置き換え、別に送る CSS の import は取り除く。
fn rewrite_imports<'a>(
	allocator: &'a Allocator,
	sources: &barrel::Sources,
	id: &str,
	at: &dyn Fn(usize, String) -> Diagnostic,
	required: Option<&HashSet<u32>>,
	env: Option<&PublicEnv>,
	program: &mut Program<'a>,
) -> Result<(Vec<Import>, crate::expressions::Rewritten), Vec<Diagnostic>> {
	let common = required.is_some();
	let mut errors = Vec::new();

	let mut imports = Vec::new();
	// `optional` なら、見つからない部品を、読んだ時点で失敗するモジュールで代える。
	let mut rewrite = |literal: &mut StringLiteral<'a>, optional: bool| -> Option<String> {
		// 孤立サロゲートを含む指定子はファイル名になれない。
		let specifier = literal.value.as_str().unwrap_or_default().to_string();

		// `barrel` が分けた import では、依存先での名前も `module` に渡す。
		let found = match specifier.split_once(barrel::MARK) {
			Some((from, name)) => barrel::locate(sources, id, from, name).map(|target| {
				let source = format!("{}{}{}", target.id, barrel::MARK, target.name);

				(target.id, source, Some(target.name.into_boxed_str()))
			}),
			None => resolve(&sources.root, id, &specifier)
				.or_else(|error| {
					(optional && barrel::is_package(id))
						.then(|| crate::builtins::MISSING.to_string())
						.ok_or(error)
				})
				.map(|target| (target.clone(), target, None)),
		};

		match found {
			Ok((target, source, exported)) => {
				literal.value = allocator.alloc_str(&source).into();
				literal.raw = None;
				imports.push(Import {
					specifier,
					id: target.clone(),
					exported,
				});
				Some(target)
			}
			Err(message) => {
				// CommonJS のファイルでは、その形式の読み込みであることも伝える。
				let message = if common {
					format!("Cannot resolve a CommonJS dependency: {message}")
				} else {
					message
				};

				errors.push(at(literal.span.start as usize, message));
				None
			}
		}
	};

	let mut css_bindings = Vec::new();
	let mut named_css = Vec::new();
	let mut named_data = Vec::new();

	program.body.retain_mut(|statement| match statement {
		Statement::ImportDeclaration(import) => {
			let offset = import.source.span.start as usize;
			let bound = import.specifiers.as_ref().is_some_and(|s| !s.is_empty());
			let named = import.specifiers.iter().flatten().any(|specifier| {
				matches!(specifier, ImportDeclarationSpecifier::ImportSpecifier(_))
			});

			match rewrite(&mut import.source, false) {
				Some(target) if named && is_css_module(&target) => {
					named_css.push(offset);
					true
				}
				Some(target)
					if named
						&& (is_asset(&target)
							|| (is_json(&target) && !barrel::is_package(&target))) =>
				{
					named_data.push(offset);
					true
				}
				Some(target) if is_css(&target) && !is_css_module(&target) => {
					if bound {
						css_bindings.push(offset);
					}

					false
				}
				_ => true,
			}
		}
		Statement::ExportAllDeclaration(export) => {
			rewrite(&mut export.source, false);
			true
		}
		Statement::ExportFromDeclaration(export) => {
			rewrite(&mut export.source, false);
			true
		}
		_ => true,
	});

	// CommonJS の require は、書かれた場所で評価する依存として静的な import の後に並べる。
	let mut found: Vec<(usize, String)> = match required {
		Some(calls) => crate::commonjs::rewrite(allocator, program, calls, &mut rewrite)
			.into_iter()
			.map(|(offset, message)| (offset, message.to_string()))
			.collect(),
		None => Vec::new(),
	};

	// その後に、必要になったときだけ評価する依存先をたどる。
	let mut expressions =
		crate::expressions::rewrite(allocator, program, env, barrel::is_package(id), rewrite);

	found.append(&mut expressions.found);

	for (offset, message) in found {
		errors.push(at(offset, message));
	}

	for offset in named_css {
		let message = "CSS modules have only a default export; write `import styles from`";

		errors.push(at(offset, message.to_string()));
	}

	for offset in named_data {
		let message = "data and asset files have only a default export; write `import value from`";

		errors.push(at(offset, message.to_string()));
	}

	for offset in css_bindings {
		let message =
			"only *.module.css files can be imported by name; write `import \"./file.css\"`";

		errors.push(at(offset, message.to_string()));
	}

	if errors.is_empty() {
		Ok((imports, expressions))
	} else {
		Err(errors)
	}
}
