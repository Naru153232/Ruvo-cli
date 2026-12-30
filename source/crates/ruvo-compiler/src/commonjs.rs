//! CommonJS のファイル (`require` / `module.exports`) を Engine が読む関数本体にする。
//!
//! 文字列で書いた `require("x")` だけをビルド時に解決して `__import` の呼び出しに置き換える。
//! 本体は Node.js と同じ `module` / `exports` / `require` を引数に持つ関数で包み、
//! 評価の後に `module.exports` の内容を ES モジュールの公開名としても見せる。

use std::collections::HashSet;

use oxc::allocator::{Allocator, TakeIn, Vec as ArenaVec};
use oxc::ast::ast::{
	Argument, CallExpression, Expression, Program, Statement, StringLiteral, TryStatement,
};
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{Visit, VisitMut, walk, walk_mut};
use oxc::semantic::Scoping;
use oxc::span::Span;

use crate::assets::is_asset;
use crate::css_modules::is_css_module;
use crate::json::is_json;
use crate::resolve::is_css;

/// 依存先の `module.exports`、または ES モジュールの公開値を返す補助関数の名前。
const REQUIRE: &str = "__ruvoRequire";

/// JSON や素材のように default だけを持つ依存先から、その値を返す補助関数の名前。
const REQUIRE_DEFAULT: &str = "__ruvoRequireDefault";

/// 本体の前に置く文。行番号がずれないよう改行を入れない。
const HEAD: &str = concat!(
	"const __cjs = { exports: {} };",
	"__export({ \"default\": () => { const e = __cjs.exports; ",
	"return e && e.__esModule && \"default\" in e ? e.default : e; }, ",
	"\"module.exports\": () => __cjs.exports });",
	"(function (module, exports, require, __ruvoRequire, __ruvoRequireDefault) {"
);

/// `require` した依存先の値を返す関数。
macro_rules! interop {
	() => {
		concat!(
			"function (m) { if (\"module.exports\" in m) { return m[\"module.exports\"]; } ",
			// 同じ依存先には同じ値を返すので、ファイルをまたいで覚えておく。
			"const cache = globalThis.__ruvoInterop || (globalThis.__ruvoInterop = new WeakMap()); ",
			"if (cache.has(m)) { return cache.get(m); } ",
			// default だけを公開する ES モジュールは、CommonJS 版の `module.exports` と同じ値にする。
			"const only = Object.keys(m).join() === \"default\" ? m.default : null; ",
			"if (typeof only === \"function\" && Object.isExtensible(only)) { ",
			"if (!(\"default\" in only)) { Object.defineProperty(only, \"default\", { value: only, configurable: true, writable: true }); } ",
			"cache.set(m, only); return only; } ",
			"const copy = { __esModule: true }; ",
			"for (const key of Object.keys(m)) { ",
			"Object.defineProperty(copy, key, { enumerable: true, get: () => m[key] }); } ",
			"cache.set(m, copy); return copy; }"
		)
	};
}

/// default export だけを持つ依存先の値を返す関数。
macro_rules! interop_default {
	() => {
		"function (m) { return m.default; }"
	};
}

/// 本体の後に置く文。`module.exports` のキーを名前付きの公開値にする。
const TAIL: &str = concat!(
	"\n}).call(__cjs.exports, __cjs, __cjs.exports, ",
	"function (name) { throw new Error(__ruvoMessage(\"js.require_unresolved\", JSON.stringify(name))); }, ",
	interop!(),
	", ",
	interop_default!(),
	");",
	"{ const e = __cjs.exports; ",
	"if (e !== null && (typeof e === \"object\" || typeof e === \"function\")) { __exportStar(e); } }"
);

/// ES モジュールの中で `require` を使うときに、本体の前に置く文。行番号がずれないよう改行を入れない。
pub(crate) fn helpers() -> String {
	format!(
		"const {REQUIRE} = {};const {REQUIRE_DEFAULT} = {};",
		interop!(),
		interop_default!(),
	)
}

/// ES モジュールの中の、宣言のない `require` の呼び出し先の位置を返す。
pub(crate) fn find_in_module(program: &Program<'_>, scoping: &Scoping) -> Option<HashSet<u32>> {
	let uses = scoping
		.root_unresolved_references()
		.keys()
		.any(|name| name.as_str() == "require");

	if !uses {
		return None;
	}

	let mut calls = Calls {
		scoping,
		found: HashSet::new(),
	};

	calls.visit_program(program);

	// 文字列を書いた呼び出しがなければ、何も足さない。
	(!calls.found.is_empty()).then_some(calls.found)
}

/// CommonJS のファイルなら、解決の対象になる `require` の呼び出し先の位置を返す。
///
/// import も export もなく、宣言のない `require` / `module` / `exports` を使うファイルを
/// CommonJS とみなす。同じ名前の引数や変数を指す `require` は対象にしない。
pub(crate) fn find(program: &Program<'_>, scoping: &Scoping) -> Option<HashSet<u32>> {
	let common = !program.body.iter().any(Statement::is_module_declaration)
		&& scoping
			.root_unresolved_references()
			.keys()
			.any(|name| matches!(name.as_str(), "require" | "module" | "exports"));

	if !common {
		return None;
	}

	let mut calls = Calls {
		scoping,
		found: HashSet::new(),
	};

	calls.visit_program(program);
	Some(calls.found)
}

/// 宣言のない `require` を呼ぶ位置を集める。
struct Calls<'s> {
	scoping: &'s Scoping,
	found: HashSet<u32>,
}

impl<'a> Visit<'a> for Calls<'_> {
	/// 呼び出し先が、どの宣言にも結び付かない `require` なら記録する。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		if let Expression::Identifier(callee) = &call.callee
			&& callee.name == "require"
			&& matches!(call.arguments.first(), Some(Argument::StringLiteral(_)))
		{
			let declared = callee
				.reference_id
				.get()
				.and_then(|reference| self.scoping.get_reference(reference).symbol_id())
				.is_some();

			if !declared {
				self.found.insert(callee.span.start);
			}
		}

		walk::walk_call_expression(self, call);
	}
}

/// `calls` にある `require("x")` を `__ruvoRequire(__import("解決した id"))` に置き換える。
///
/// 文字列一つ以外を渡す `require` は残し、実行時に理由を示す例外にする。
/// パッケージには、動かない環境向けの分岐にそのような呼び出しを持つものがあるため。
pub(crate) fn rewrite<'a>(
	allocator: &'a Allocator,
	program: &mut Program<'a>,
	calls: &HashSet<u32>,
	optional: bool,
	mut resolve: impl FnMut(&mut StringLiteral<'a>, bool) -> Option<String>,
) -> Vec<(usize, &'static str)> {
	let mut visitor = Requires {
		builder: AstBuilder::new(allocator),
		resolve: &mut resolve,
		calls,
		found: Vec::new(),
		is_guarded: optional,
	};

	visitor.visit_program(program);
	visitor.found
}

struct Requires<'a, 'b> {
	builder: AstBuilder<'a>,
	resolve: &'b mut dyn FnMut(&mut StringLiteral<'a>, bool) -> Option<String>,
	calls: &'b HashSet<u32>,
	found: Vec<(usize, &'static str)>,
	/// 失敗を受け止める `try` の中か。
	is_guarded: bool,
}

impl<'a> VisitMut<'a> for Requires<'a, '_> {
	/// `try` の中の `require` は、なくてもよい部品を読むためのものとして扱う。
	fn visit_try_statement(&mut self, statement: &mut TryStatement<'a>) {
		let guarded = self.is_guarded || statement.handler.is_some();
		let before = std::mem::replace(&mut self.is_guarded, guarded);

		self.visit_block_statement(&mut statement.block);
		self.is_guarded = before;

		if let Some(handler) = &mut statement.handler {
			self.visit_catch_clause(handler);
		}

		if let Some(finalizer) = &mut statement.finalizer {
			self.visit_block_statement(finalizer);
		}
	}

	/// 引数の中の `require` を先に処理してから、この式が対象かを調べる。
	fn visit_expression(&mut self, expression: &mut Expression<'a>) {
		walk_mut::walk_expression(self, expression);

		let Expression::CallExpression(call) = expression else {
			return;
		};
		let Expression::Identifier(callee) = &call.callee else {
			return;
		};
		let callee_span = callee.span;

		if callee.name != "require"
			|| !self.calls.contains(&callee_span.start)
			|| call.arguments.len() != 1
		{
			return;
		}

		let span = call.span;
		let Some(Argument::StringLiteral(literal)) = call.arguments.first_mut() else {
			return;
		};
		let Some(target) = (self.resolve)(literal, self.is_guarded) else {
			return;
		};

		// 通常の CSS は値を持たず、別に送る。文として書かれた import だけがその対象になる。
		if is_css(&target) && !is_css_module(&target) {
			self.found.push((
				span.start as usize,
				"require in CommonJS cannot load plain CSS. Use an import statement",
			));
			return;
		}

		let helper = if is_json(&target) || is_asset(&target) || is_css_module(&target) {
			REQUIRE_DEFAULT
		} else {
			REQUIRE
		};
		let builder = &self.builder;

		// 配布時の到達判定が読めるよう、依存先は `__import("id")` の形で残す。
		call.callee = Expression::new_identifier(callee_span, "__import", builder);
		let inner = expression.take_in(builder);
		let outer =
			Expression::new_identifier(Span::new(span.start, span.start + 7), helper, builder);
		let args = ArenaVec::from_array_in([Argument::from(inner)], builder);

		*expression = Expression::new_call_expression(span, outer, None, args, false, builder);
	}
}

/// 関数本体にした CommonJS のコードを、`module` と `exports` を渡す関数で包む。
pub(crate) fn wrap(body: &str) -> String {
	format!("{HEAD}{body}{TAIL}")
}
