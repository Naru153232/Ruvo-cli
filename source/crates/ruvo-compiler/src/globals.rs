//! コードが使うブラウザと Node.js の全体の値を調べ、必要な代わりだけをモジュールの前に足す。
//!
//! ネイティブの JavaScript エンジンには `fetch` や `URL` がない。使うモジュールだけが
//! 代わりを読み込むので、使わないアプリの大きさは変わらない。ブラウザでは元の機能を使う。

use std::collections::{HashMap, HashSet};
use std::path::Path;

use oxc::ast::ast::{
	BindingPattern, Expression, IdentifierReference, ObjectPattern, Program,
	StaticMemberExpression, UnaryExpression, VariableDeclarator,
};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::Scoping;
use oxc::syntax::operator::UnaryOperator;

use crate::barrel::is_package;
use crate::script::Import;

/// 全体の値の名前と、それを足すモジュール。
const WEB: [(&str, &[&str]); 10] = [
	(
		"ruvo-web:text",
		&["TextEncoder", "TextDecoder", "atob", "btoa"],
	),
	(
		"ruvo-web:events",
		&[
			"AbortController",
			"AbortSignal",
			"CloseEvent",
			"CustomEvent",
			"DOMException",
			"ErrorEvent",
			"Event",
			"EventTarget",
			"MessageEvent",
			"ProgressEvent",
		],
	),
	("ruvo-web:crypto", &["crypto", "CryptoKey"]),
	("ruvo-web:url", &["URL", "URLSearchParams"]),
	(
		"ruvo-web:streams",
		&["ReadableStream", "TransformStream", "WritableStream"],
	),
	(
		"ruvo-web:body",
		&["Blob", "File", "FormData", "Headers", "Request", "Response"],
	),
	("ruvo-web:fetch", &["fetch"]),
	("ruvo-web:xhr", &["XMLHttpRequest"]),
	("ruvo-web:socket", &["WebSocket"]),
	(
		"ruvo-web:clone",
		&["MessageChannel", "MessagePort", "structuredClone"],
	),
];

/// すべての全体の値を持つオブジェクトの名前。
const ROOTS: [&str; 4] = ["globalThis", "self", "window", "global"];

/// モジュールの前に置く文と、その文が読む依存。
#[derive(Default)]
pub(crate) struct Globals {
	/// 行番号がずれないよう改行を入れない。
	pub prelude: String,
	pub imports: Vec<Import>,
}

impl Globals {
	/// 副作用だけの依存を足す。
	fn load(&mut self, id: &str) {
		self.prelude.push_str(&format!("__import(\"{id}\");"));
		self.depend(id);
	}

	/// 依存の公開値を `binding` で受け取る。
	fn bind(&mut self, binding: &str, id: &str) {
		self.prelude
			.push_str(&format!("const {binding} = __import(\"{id}\");"));
		self.depend(id);
	}

	/// 依存を記録する。
	fn depend(&mut self, id: &str) {
		self.imports.push(Import {
			specifier: id.to_string(),
			id: id.to_string(),
			exported: None,
		});
	}
}

/// アプリとパッケージのコードが使う値を調べる。SDK と代わりのモジュール自身は対象にしない。
pub(crate) fn find(root: &Path, id: &str, program: &Program<'_>, scoping: &Scoping) -> Globals {
	let mut globals = Globals::default();

	if root.as_os_str().is_empty() || crate::resolve::is_sdk(id) {
		return globals;
	}

	let counts: HashMap<&str, usize> = scoping
		.root_unresolved_references()
		.iter()
		.map(|(name, references)| (name.as_str(), references.len()))
		.collect();
	let has_root = ROOTS.iter().any(|name| counts.contains_key(name));
	let watched = |name: &str| {
		WEB.iter().any(|(_, names)| names.contains(&name))
			|| matches!(
				name,
				"Buffer" | "process" | "navigator" | "setImmediate" | "clearImmediate" | "__DEV__"
			)
	};

	if !has_root
		&& !counts
			.keys()
			.any(|name| watched(name) || *name == "document")
	{
		return globals;
	}

	let mut usage = Usage::new(scoping, has_root);

	usage.visit_program(program);

	// `typeof X` で有無を調べるだけなら、ないものとして動ける。
	let used = |name: &str| {
		counts
			.get(name)
			.is_some_and(|count| *count > usage.checked.get(name).copied().unwrap_or(0))
	};
	let package = is_package(id);

	// React Native の開発用の目印。Ruvo では配布用の分岐を選ぶ。
	if counts.contains_key("__DEV__") {
		globals.prelude.push_str("const __DEV__ = false;");
	}

	if package {
		// Ruvo の Web ホストにも、部品が操作できる DOM はない。`typeof window` で処理を分ける
		// パッケージに、すべての OS で DOM を使わない側を選ばせる。
		for name in ["window", "document"] {
			if counts.contains_key(name) {
				globals
					.prelude
					.push_str(&format!("const {name} = undefined;"));
			}
		}

		for name in ["self", "global"] {
			if counts.contains_key(name) {
				globals
					.prelude
					.push_str(&format!("const {name} = globalThis;"));
			}
		}

		if usage.uses_process {
			globals.bind("{ \"module.exports\": process }", "ruvo-node:process");
		} else if counts.contains_key("process") {
			globals
				.prelude
				.push_str("const process = { env: { NODE_ENV: \"production\" } };");
		}

		if used("navigator") {
			globals.prelude.push_str(
				"const navigator = globalThis.navigator ?? { userAgent: \"Ruvo\", platform: \"\", language: \"en\", languages: [\"en\"], onLine: true };",
			);
		}
	}

	// 有無を調べてから使うパッケージは、ない環境向けの処理を持っている。大きな Buffer は入れない。
	if used("Buffer") && !usage.checked.contains_key("Buffer") {
		globals.bind("{ Buffer }", "ruvo-node:buffer");
	}

	let immediate: Vec<&str> = ["setImmediate", "clearImmediate"]
		.into_iter()
		.filter(|name| used(name))
		.collect();

	if !immediate.is_empty() {
		globals.bind(
			&format!("{{ {} }}", immediate.join(", ")),
			"ruvo-node:timers",
		);
	}

	for (module, names) in WEB {
		if names
			.iter()
			.any(|name| used(name) || usage.members.contains(*name))
		{
			globals.load(module);
		}
	}

	globals
}

/// 名前の使われ方。
struct Usage<'s> {
	scoping: &'s Scoping,
	/// `globalThis` などを使うファイルか。
	has_root: bool,
	/// `typeof X` の回数。
	checked: HashMap<String, usize>,
	/// 全体のオブジェクトから取り出している名前。
	members: HashSet<String>,
	/// `process.env` のほかの値も読むか。
	uses_process: bool,
	/// `process.env` として読んだ位置。
	environment: HashSet<u32>,
}

impl<'s> Usage<'s> {
	/// 何も見つけていない状態。
	fn new(scoping: &'s Scoping, has_root: bool) -> Self {
		Self {
			scoping,
			has_root,
			checked: HashMap::new(),
			members: HashSet::new(),
			uses_process: false,
			environment: HashSet::new(),
		}
	}

	/// どの宣言にも結び付かない名前か。
	fn is_free(&self, identifier: &IdentifierReference<'_>) -> bool {
		identifier
			.reference_id
			.get()
			.and_then(|reference| self.scoping.get_reference(reference).symbol_id())
			.is_none()
	}

	/// 全体のオブジェクトを直接指す式か。
	fn is_root(&self, expression: &Expression<'_>) -> bool {
		matches!(expression.get_inner_expression(), Expression::Identifier(name)
			if ROOTS.contains(&name.name.as_str()) && self.is_free(name))
	}

	/// 取り出した名前を記録する。`fetch` のように変数にも使う小文字の名前は、直接の場合だけ。
	fn member(&mut self, name: &str, direct: bool) {
		let distinctive = name.starts_with(|first: char| first.is_ascii_uppercase());

		if direct || (self.has_root && distinctive) {
			self.members.insert(name.to_string());
		}
	}
}

impl<'a> Visit<'a> for Usage<'_> {
	/// `typeof X` を数える。中の名前は、ほかの使い方として扱わない。
	fn visit_unary_expression(&mut self, expression: &UnaryExpression<'a>) {
		if expression.operator == UnaryOperator::Typeof
			&& let Expression::Identifier(name) = expression.argument.get_inner_expression()
		{
			*self.checked.entry(name.name.to_string()).or_default() +=
				usize::from(self.is_free(name));
			return;
		}

		walk::walk_unary_expression(self, expression);
	}

	/// `process.env` と、`globalThis.X` の形を調べる。
	fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
		if let Expression::Identifier(object) = &member.object
			&& object.name == "process"
			&& member.property.name == "env"
		{
			self.environment.insert(object.span.start);
		}

		let direct = self.is_root(&member.object);

		self.member(&member.property.name, direct);
		walk::walk_static_member_expression(self, member);
	}

	fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
		self.uses_process |= identifier.name == "process"
			&& self.is_free(identifier)
			&& !self.environment.contains(&identifier.span.start);
	}

	/// `const { fetch } = globalThis` の形を調べる。
	fn visit_variable_declarator(&mut self, declarator: &VariableDeclarator<'a>) {
		if let (BindingPattern::ObjectPattern(pattern), Some(init)) =
			(&declarator.id, &declarator.init)
			&& self.is_root(init)
		{
			for property in &pattern.properties {
				if let Some(name) = property
					.key
					.static_name()
					.and_then(|name| name.into_cow_str())
				{
					self.member(&name, true);
				}
			}
		}

		walk::walk_variable_declarator(self, declarator);
	}

	/// 全体のオブジェクトを変数に入れてから取り出す場合に備え、特徴のある名前を記録する。
	fn visit_object_pattern(&mut self, pattern: &ObjectPattern<'a>) {
		for property in &pattern.properties {
			if let Some(name) = property
				.key
				.static_name()
				.and_then(|name| name.into_cow_str())
			{
				self.member(&name, false);
			}
		}

		walk::walk_object_pattern(self, pattern);
	}
}
