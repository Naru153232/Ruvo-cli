//! 再読み込みで state が残るよう、利用者のソースに印を付ける。
//!
//! 書き換えは文字列の挿入で行を増やさないため、行番号は変わらない。
//! - `const count = state(0)` には変数名から作ったキーを足す(コンポーネント外はモジュール id 付き)。
//! - コンポーネント(大文字で始まる直下の関数)には `$$ruvo = "id#Name"` を付ける。
//! - entry の default export は SDK に渡して表示させる。

use std::collections::HashSet;

use oxc::allocator::Allocator;
use oxc::ast::ast::{
	Argument, ArrowFunctionBody, BindingPattern, Declaration, ExportDefaultDeclarationKind,
	Expression, ImportDeclarationSpecifier, ModuleExportName, Statement, VariableDeclaration,
};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType, Span};

/// 名前のない default export に付ける名前。
const ANONYMOUS: &str = "__ruvoApp";

/// 印を付けたソースと、その位置を元のソースの位置に戻すための編集の記録。
pub(crate) struct Marked {
	pub text: String,
	/// 元のソースでの `(開始, 終了, 置き換えた文字列の長さ)`。開始の順に並ぶ。
	edits: Vec<(usize, usize, usize)>,
	/// 元のソースの長さ。末尾に足した起動処理の位置は、ここに丸める。
	length: usize,
}

impl Marked {
	/// 何も変えていないソース。
	pub(crate) fn unchanged(source: &str) -> Self {
		Marked {
			text: source.to_string(),
			edits: Vec::new(),
			length: source.len(),
		}
	}

	/// 印を付けた後の位置を、利用者が書いたソースの位置に戻す。
	/// 足した文字列の中を指す位置は、足した場所に戻す。
	pub(crate) fn original(&self, offset: usize) -> usize {
		let mut shift = 0_isize;

		for (start, end, inserted) in &self.edits {
			let marked_start = (*start as isize + shift) as usize;

			if offset < marked_start {
				break;
			}

			if offset < marked_start + inserted {
				return *start;
			}

			shift += *inserted as isize - (*end - *start) as isize;
		}

		((offset as isize - shift).max(0) as usize).min(self.length)
	}
}

/// 印を付けたソースを返す。構文エラーがあれば何も変えず、後段の診断に任せる。
pub(crate) fn mark(id: &str, source: &str, source_type: SourceType, entry: bool) -> Marked {
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, source, source_type).parse();

	if !parsed.diagnostics.is_empty() {
		return Marked::unchanged(source);
	}

	let body = &parsed.program.body;

	// `state` と `useState` が取り込まれたローカル名。
	let mut hooks = HashSet::new();

	for statement in body {
		let Statement::ImportDeclaration(import) = statement else {
			continue;
		};

		if import.source.value.as_str() != Some("ruvo") {
			continue;
		}

		for specifier in import.specifiers.iter().flatten() {
			if let ImportDeclarationSpecifier::ImportSpecifier(named) = specifier
				&& matches!(export_name(&named.imported), "state" | "useState")
			{
				hooks.insert(named.local.name.as_str());
			}
		}
	}

	let mut marker = Marker {
		id,
		source,
		hooks,
		stable: crate::stable::Stable::new(&parsed.program),
		edits: Vec::new(),
	};
	let mut default = None;

	for statement in body {
		match statement {
			Statement::VariableDeclaration(declaration) => marker.variables(declaration),
			Statement::FunctionDeclaration(function) => {
				if let (Some(name), Some(body)) = (&function.id, &function.body) {
					marker.component(name.name.as_str(), function.span, &body.statements);
				}
			}
			Statement::ExportDeclaration(export) => match &export.declaration {
				Declaration::VariableDeclaration(declaration) => marker.variables(declaration),
				Declaration::FunctionDeclaration(function) => {
					if let (Some(name), Some(body)) = (&function.id, &function.body) {
						marker.component(name.name.as_str(), function.span, &body.statements);
					}
				}
				_ => {}
			},
			Statement::ExportDefaultDeclaration(export) => match &export.declaration {
				ExportDefaultDeclarationKind::FunctionDeclaration(function) => {
					let Some(body) = &function.body else { continue };
					let name = match &function.id {
						Some(name) => name.name.as_str(),
						None => {
							let params = function
								.type_parameters
								.as_ref()
								.map_or(function.params.span, |t| t.span);

							marker.insert(params.start, format!(" {ANONYMOUS}"));
							ANONYMOUS
						}
					};

					marker.component_body(&body.statements);
					// default export は名前に関係なくコンポーネントとして扱う。
					marker.tag(name, function.span.end);
					default = Some(name.to_string());
				}
				ExportDefaultDeclarationKind::ClassDeclaration(_)
				| ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => {}
				ExportDefaultDeclarationKind::Identifier(name) => {
					default = Some(name.name.to_string())
				}
				expression => {
					let inner = expression
						.as_expression()
						.map(Expression::without_parentheses);
					let function = matches!(
						inner,
						Some(
							Expression::ArrowFunctionExpression(_)
								| Expression::FunctionExpression(_)
						)
					);

					// 名前のない関数でも、直下の state は宣言の順ではなく変数名で引き継ぐ。
					match inner {
						Some(Expression::ArrowFunctionExpression(arrow)) => {
							if let ArrowFunctionBody::FunctionBody(body) = &arrow.body {
								marker.component_body(&body.statements);
							}
						}
						Some(Expression::FunctionExpression(function)) => {
							if let Some(body) = &function.body {
								marker.component_body(&body.statements);
							}
						}
						_ => {}
					}

					// entry 以外でも、無名のコンポーネントには識別子が要る。
					if entry || function {
						let start = expression.span().start;

						marker.replace(
							Span::new(export.span.start, start),
							format!("const {ANONYMOUS} = "),
						);

						if function {
							marker.tag(ANONYMOUS, export.span.end);
						}

						marker.insert(export.span.end, format!(";export default {ANONYMOUS};"));
						default = Some(ANONYMOUS.to_string());
					}
				}
			},
			Statement::ExportFromDeclaration(export) if entry => {
				for specifier in &export.specifiers {
					if export_name(&specifier.exported) == "default" {
						// 再エクスポートは束縛を作らないので、表示用に取り込み直す。
						let local = quote(export_name(&specifier.local));
						let from = quote(export.source.value.as_str().unwrap_or_default());

						marker.insert(
							export.span.end,
							format!(";import {{ {local} as {ANONYMOUS} }} from {from};"),
						);
						default = Some(ANONYMOUS.to_string());
					}
				}
			}
			Statement::ExportNamedDeclaration(export) => {
				for specifier in &export.specifiers {
					if export_name(&specifier.exported) == "default" {
						default = Some(export_name(&specifier.local).to_string());
					}
				}
			}
			_ => {}
		}
	}

	// 依存配列のない useEffect に、参照する値の一覧を足す。
	for (at, text) in crate::captures::captures(&parsed.program) {
		marker.insert(at, text);
	}

	let mut marked = marker.apply();

	if entry && let Some(name) = default {
		marked.text.push_str(&format!(
			"\nimport {{ __ruvoStart }} from \"ruvo\";\n__ruvoStart({name}, {});\n",
			quote(id)
		));
	}

	marked
}

/// import / export の名前を取り出す。
fn export_name<'a>(name: &'a ModuleExportName) -> &'a str {
	match name {
		ModuleExportName::IdentifierName(name) => name.name.as_str(),
		ModuleExportName::IdentifierReference(name) => name.name.as_str(),
		ModuleExportName::StringLiteral(name) => name.value.as_str().unwrap_or_default(),
	}
}

/// JavaScript の文字列リテラルにする。
fn quote(text: &str) -> String {
	let escaped = text
		.replace('\\', "\\\\")
		.replace('"', "\\\"")
		.replace('\n', "\\n")
		.replace('\r', "\\r");

	format!("\"{escaped}\"")
}

struct Marker<'s> {
	id: &'s str,
	source: &'s str,
	hooks: HashSet<&'s str>,
	/// effect と computed を取り込んでいるファイルだけ、使い回せる呼び出しを調べる。
	stable: Option<crate::stable::Stable>,
	/// ソースへの置換 `(開始, 終了, 文字列)`。
	edits: Vec<(usize, usize, String)>,
}

impl<'s> Marker<'s> {
	/// 指定位置に文字列を挿入する。
	fn insert(&mut self, at: u32, text: String) {
		self.edits.push((at as usize, at as usize, text));
	}

	/// 指定範囲を置き換える。
	fn replace(&mut self, span: Span, text: String) {
		self.edits
			.push((span.start as usize, span.end as usize, text));
	}

	/// 編集を後ろから順に適用し、位置を戻すための記録を残す。
	fn apply(mut self) -> Marked {
		self.edits.sort_by_key(|edit| (edit.0, edit.1));

		let edits = (self.edits.iter())
			.map(|(start, end, text)| (*start, *end, text.len()))
			.collect();
		let mut text = self.source.to_string();

		for (start, end, replacement) in self.edits.into_iter().rev() {
			text.replace_range(start..end, &replacement);
		}

		Marked {
			text,
			edits,
			length: self.source.len(),
		}
	}

	/// コンポーネントに識別子を付ける。
	fn tag(&mut self, name: &str, at: u32) {
		let value = quote(&format!("{}#{name}", self.id));

		self.insert(at, format!(";{name}.$$ruvo = {value};"));
	}

	/// 大文字で始まる関数はコンポーネントとして扱う。
	fn component(&mut self, name: &str, span: Span, body: &[Statement<'s>]) {
		if name.starts_with(|c: char| c.is_uppercase()) {
			self.component_body(body);
			self.tag(name, span.end);
		}
	}

	/// コンポーネント直下の state 宣言に変数名のキーを、使い回せる effect と computed に
	/// 通し番号のキーを付ける。
	fn component_body(&mut self, body: &[Statement<'s>]) {
		for statement in body {
			if let Statement::VariableDeclaration(declaration) = statement {
				self.keys(declaration, "");
			}
		}

		let reusable = self.stable.as_ref().map(|stable| stable.keys(body));

		for (at, key) in reusable.into_iter().flatten() {
			self.insert(at, key);
		}
	}

	/// モジュール直下の変数宣言を調べる。
	fn variables(&mut self, declaration: &VariableDeclaration<'s>) {
		let prefix = format!("{}#", self.id);

		self.keys(declaration, &prefix);

		for declarator in &declaration.declarations {
			let BindingPattern::BindingIdentifier(name) = &declarator.id else {
				continue;
			};
			let statements = match &declarator.init {
				Some(Expression::ArrowFunctionExpression(arrow)) => match &arrow.body {
					ArrowFunctionBody::FunctionBody(body) => &body.statements[..],
					// `() => <View/>` には state の宣言がない。
					_ => &[],
				},
				Some(Expression::FunctionExpression(function)) => match &function.body {
					Some(body) => &body.statements[..],
					None => continue,
				},
				_ => continue,
			};

			self.component(name.name.as_str(), declaration.span, statements);
		}
	}

	/// `state(...)` / `useState(...)` の呼び出しへキー引数を足す。
	fn keys(&mut self, declaration: &VariableDeclaration<'s>, prefix: &str) {
		for declarator in &declaration.declarations {
			// `state(0) as any`、`satisfies`、`!`、括弧は外して、中の呼び出しを見る。
			let init = declarator
				.init
				.as_ref()
				.map(Expression::get_inner_expression);

			let Some(Expression::CallExpression(call)) = init else {
				continue;
			};
			let Expression::Identifier(callee) = &call.callee else {
				continue;
			};

			if !self.hooks.contains(callee.name.as_str()) || call.arguments.len() > 1 {
				continue;
			}

			let name = match &declarator.id {
				BindingPattern::BindingIdentifier(name) => name.name.as_str(),
				BindingPattern::ArrayPattern(array) => match array.elements.first() {
					Some(Some(BindingPattern::BindingIdentifier(name))) => name.name.as_str(),
					_ => continue,
				},
				_ => continue,
			};
			let key = quote(&format!("{prefix}{name}"));

			match call.arguments.first().map(Argument::span) {
				Some(argument) => self.insert(argument.end, format!(", {key}")),
				// `state()` は閉じ括弧の前に入れる。
				None => self.insert(call.span.end - 1, format!("undefined, {key}")),
			}
		}
	}
}
