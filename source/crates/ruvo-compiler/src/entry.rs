//! エントリが、画面を表示するか (`render` を呼ぶか、画面を返す関数を default export する) を調べる。
//!
//! default export がなくても、クラスでも、変換は成功して空の画面になる。変換そのものは
//! 画面を持たないモジュールにも使うため失敗にはせず、CLI が開発者に知らせるための診断を返す。

use oxc::allocator::Allocator;
use oxc::ast::ast::{ExportDefaultDeclarationKind, Statement};
use oxc::parser::Parser;
use oxc::span::SourceType;

use crate::module::name_of;
use crate::{Compiler, Diagnostic, diagnostics};

const NO_DEFAULT: &str = "No default export of a function returning the screen. Write `export default function App() { … }`";
const CLASS_DEFAULT: &str =
	"The default export is a class. Default export a function returning the screen";

/// ソースを調べ、問題があれば診断を返す。構文エラーは変換時の診断に任せる。
fn problem(id: &str, source: &str) -> Option<Diagnostic> {
	let source_type = SourceType::from_path(id).ok()?.with_module(true);
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, source, source_type).parse();

	if !parsed.diagnostics.is_empty() {
		return None;
	}

	// `render(App)` を自分で呼ぶ入口 (src/index.ts) は、default export がなくてよい。
	let renders = parsed.program.body.iter().any(|statement| {
		matches!(statement, Statement::ImportDeclaration(import)
			if matches!(import.source.value.as_str(), Some("ruvo" | "ruvo/core" | "ruvo/app"))
				&& import.specifiers.iter().flatten().any(|item| item.local().name == "render"))
	});

	if renders {
		return None;
	}

	for statement in &parsed.program.body {
		match statement {
			Statement::ExportDefaultDeclaration(export) => match &export.declaration {
				ExportDefaultDeclarationKind::ClassDeclaration(_) => {
					let offset = export.span.start as usize;

					return Some(diagnostics::at(id, source, offset, CLASS_DEFAULT));
				}
				// 型だけの default export は、実行時には何も公開しない。
				ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => {}
				_ => return None,
			},
			Statement::ExportFromDeclaration(export)
				if (export.specifiers.iter()).any(|item| name_of(&item.exported) == "default") =>
			{
				return None;
			}
			Statement::ExportNamedDeclaration(export)
				if (export.specifiers.iter()).any(|item| name_of(&item.exported) == "default") =>
			{
				return None;
			}
			_ => {}
		}
	}

	Some(diagnostics::whole_file(id, NO_DEFAULT))
}

impl Compiler {
	/// エントリが画面を返す関数を default export していなければ、その診断を返す。
	/// ファイルを読めない場合と構文エラーの場合は None で、変換時の診断に任せる。
	pub fn entry_problem(&self) -> Option<Diagnostic> {
		let source = crate::read(&self.root, &self.entry).ok()?;

		problem(&self.entry, &source)
	}
}
