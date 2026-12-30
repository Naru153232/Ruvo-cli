//! モジュールの式を検査し、文字列で指定した import() を同梱関数の呼び出しに置き換える。

use oxc::allocator::{Allocator, TakeIn, Vec as ArenaVec};
use oxc::ast::ast::{
	AccessorProperty, AccessorPropertyType, Argument, ArrowFunctionExpression, AwaitExpression,
	BindingIdentifier, Decorator, Expression, ForOfStatement, Function, ImportMeta, Program,
	StringLiteral, VariableDeclaration, VariableDeclarationKind,
};
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitMut, walk_mut};
use oxc::span::{GetSpan, Span};
use oxc::syntax::scope::ScopeFlags;

use crate::{ANY_ENV_NAME, PublicEnv, check_env_name, css_modules::is_css_module, resolve::is_css};

const LOADER: &str = "__importAsync";

/// パッケージのコードで `import.meta` の代わりに読む値の名前。
pub(crate) const META: &str = "__ruvoMeta";

/// 静的な import と同じ解決処理を使い、変換後のソースマップに元の範囲を残す。
pub(crate) fn rewrite<'a>(
	allocator: &'a Allocator,
	program: &mut Program<'a>,
	env: Option<&PublicEnv>,
	is_package: bool,
	mut resolve: impl FnMut(&mut StringLiteral<'a>, bool) -> Option<String>,
) -> Rewritten {
	let mut visitor = Expressions {
		builder: AstBuilder::new(allocator),
		resolve: &mut resolve,
		found: Vec::new(),
		depth: 0,
		lazy: false,
		shadow: None,
		env,
		allocator,
		uses_public_env: false,
		is_package,
		uses_meta: false,
	};

	// パッケージの `#!` はコマンドとして使うための行なので、取り除いて読む。
	if is_package {
		program.hashbang = None;
	}

	// 先頭の `#!` は関数の本体に入れると構文エラーになる。
	if let Some(hashbang) = &program.hashbang {
		visitor.found.push((
			hashbang.span.start as usize,
			"A leading #! line is not supported. Remove it".to_owned(),
		));
	}

	visitor.visit_program(program);

	if visitor.lazy
		&& let Some(offset) = visitor.shadow
	{
		visitor.found.push((
			offset,
			"rename __importAsync; it is reserved for dynamic import()".to_owned(),
		));
	}

	Rewritten {
		found: visitor.found,
		uses_public_env: visitor.uses_public_env,
		uses_meta: visitor.uses_meta,
	}
}

/// 書き換えの結果。
pub(crate) struct Rewritten {
	/// 使えない式の位置と理由。
	pub found: Vec<(usize, String)>,
	pub uses_public_env: bool,
	/// パッケージの `import.meta` を [`META`] に置き換えた。
	pub uses_meta: bool,
}

/// `name` の値。使えない名前や値のない名前は理由を返す。値は理由に含めない。
pub(crate) fn env_value<'a>(env: &'a PublicEnv, name: &str) -> Result<&'a str, String> {
	let missing = || format!("{name} has no value. Set it in .env or the environment");

	match env.get(name) {
		Some(Some(value)) => Ok(value),
		Some(None) => Err(missing()),
		None if env.contains_key(ANY_ENV_NAME) => {
			Err(check_env_name(name).err().unwrap_or_else(missing))
		}
		None => Err(format!(
			"{name} is not listed in publicEnv or secretEnv in ruvo.config.ts"
		)),
	}
}

struct Expressions<'a, 'b> {
	builder: AstBuilder<'a>,
	resolve: &'b mut dyn FnMut(&mut StringLiteral<'a>, bool) -> Option<String>,
	found: Vec<(usize, String)>,
	depth: usize,
	lazy: bool,
	shadow: Option<usize>,
	/// アプリのコードなら公開設定の一覧。
	env: Option<&'b PublicEnv>,
	allocator: &'a Allocator,
	uses_public_env: bool,
	is_package: bool,
	uses_meta: bool,
}

impl<'a> Expressions<'a, '_> {
	/// `import.meta.env.名前` を公開値の文字列にする。対象の形なら true。
	fn public_value(&mut self, expression: &mut Expression<'a>) -> bool {
		let Some(env) = self.env else {
			return false;
		};
		let Expression::StaticMemberExpression(member) = expression else {
			return false;
		};
		let Expression::StaticMemberExpression(object) = &member.object else {
			return false;
		};

		if object.property.name != "env" || !matches!(object.object, Expression::ImportMeta(_)) {
			return false;
		}

		let span = member.span;
		let name = member.property.name.as_str();

		match env_value(env, name) {
			Ok(value) => {
				let value = self.allocator.alloc_str(value);

				self.uses_public_env = true;
				*expression = Expression::new_string_literal(span, value, None, &self.builder);
			}
			Err(message) => self.found.push((span.start as usize, message)),
		}

		true
	}
}

impl<'a> VisitMut<'a> for Expressions<'a, '_> {
	/// 計算式や属性をホストへ渡さず、ビルド時に解決できた ID だけを引数にする。
	fn visit_expression(&mut self, expression: &mut Expression<'a>) {
		if self.public_value(expression) {
			return;
		}

		if self.is_package
			&& let Expression::ImportMeta(meta) = expression
		{
			self.uses_meta = true;
			*expression = Expression::new_identifier(meta.span, META, &self.builder);
			return;
		}

		let Expression::ImportExpression(import) = expression else {
			return walk_mut::walk_expression(self, expression);
		};
		let span = import.span;
		let offset = span.start as usize;

		// パッケージが実行時に選ぶ部品は同梱できない。使った時点で失敗する Promise にする。
		if self.is_package && !matches!(import.source, Expression::StringLiteral(_)) {
			import.source = Expression::new_string_literal(
				import.source.span(),
				crate::builtins::MISSING,
				None,
				&self.builder,
			);
			import.options = None;
		}

		if import.options.is_some() || import.phase.is_some() {
			self.found.push((
				offset,
				"dynamic import() does not support options or phases".to_owned(),
			));
			return;
		}

		let Expression::StringLiteral(literal) = &mut import.source else {
			self.found.push((
				offset,
				"dynamic import() requires a string literal".to_owned(),
			));
			return;
		};
		let Some(target) = (self.resolve)(literal, self.is_package) else {
			return;
		};

		if is_css(&target) && !is_css_module(&target) {
			self.found
				.push((offset, "use a static import for global CSS".to_owned()));
			return;
		}

		self.lazy = true;
		let builder = &self.builder;
		let callee =
			Expression::new_identifier(Span::new(span.start, span.start + 6), LOADER, builder);
		let argument = Argument::from(import.source.take_in(builder));
		let args = ArenaVec::from_array_in([argument], builder);

		*expression = Expression::new_call_expression(span, callee, None, args, false, builder);
	}

	/// 関数の引数などがローダーを隠す場合は、意図しない関数を呼ぶ前に診断する。
	fn visit_binding_identifier(&mut self, binding: &mut BindingIdentifier<'a>) {
		if binding.name == LOADER {
			self.shadow = Some(binding.span.start as usize);
		}
	}

	/// `import.meta.env.名前` として直接読んだ場合のほかは未対応。
	fn visit_import_meta(&mut self, meta: &mut ImportMeta) {
		self.found.push((
			meta.span.start as usize,
			match self.env {
				Some(_) => "Only import.meta.env.RUVO_PUBLIC_NAME written directly is supported",
				None => "import.meta is not supported",
			}
			.to_owned(),
		));
	}

	/// モジュール直下の `await` は使えない。
	fn visit_await_expression(&mut self, expression: &mut AwaitExpression<'a>) {
		if self.depth == 0 {
			self.found.push((
				expression.span.start as usize,
				"top-level await is not supported".to_owned(),
			));
		}

		walk_mut::walk_await_expression(self, expression);
	}

	/// モジュール直下の `for await` も、直下の `await` と同じく使えない。
	fn visit_for_of_statement(&mut self, statement: &mut ForOfStatement<'a>) {
		if statement.r#await && self.depth == 0 {
			self.found.push((
				statement.span.start as usize, "for await at the module top level is not supported. Put it inside an async function".to_owned(),
			));
		}

		walk_mut::walk_for_of_statement(self, statement);
	}

	/// デコレーターは変換せずに残り、実行時に構文エラーになるため、ここで知らせる。
	fn visit_decorator(&mut self, decorator: &mut Decorator<'a>) {
		self.found.push((
			decorator.span.start as usize,
			"Decorators are not supported".to_owned(),
		));
		walk_mut::walk_decorator(self, decorator);
	}

	/// `accessor` は変換されずに残り、実行時に構文エラーになる。
	fn visit_accessor_property(&mut self, property: &mut AccessorProperty<'a>) {
		if property.r#type == AccessorPropertyType::AccessorProperty {
			self.found.push((
				property.span.start as usize,
				"accessor fields are not supported. Write get and set".to_owned(),
			));
		}

		walk_mut::walk_accessor_property(self, property);
	}

	/// `using` を読めない JavaScript エンジンがあるため、どのホスト向けでも知らせる。
	fn visit_variable_declaration(&mut self, declaration: &mut VariableDeclaration<'a>) {
		if matches!(
			declaration.kind,
			VariableDeclarationKind::Using | VariableDeclarationKind::AwaitUsing
		) {
			self.found.push((
				declaration.span.start as usize,
				"using declarations are not supported. Clean up with try and finally".to_owned(),
			));
		}

		walk_mut::walk_variable_declaration(self, declaration);
	}

	/// 関数の中かどうかを数える。
	fn visit_function(&mut self, function: &mut Function<'a>, flags: ScopeFlags) {
		self.depth += 1;
		walk_mut::walk_function(self, function, flags);
		self.depth -= 1;
	}

	/// アロー関数も同じ。
	fn visit_arrow_function_expression(&mut self, arrow: &mut ArrowFunctionExpression<'a>) {
		self.depth += 1;
		walk_mut::walk_arrow_function_expression(self, arrow);
		self.depth -= 1;
	}
}
