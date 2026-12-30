//! アプリに入る npm パッケージのコードから、利用者が確認した方がよい処理を探す。
//!
//! 静的な検査なので、安全を保証するものではない。難読化されたコードや、名前を
//! 組み立てて呼ぶ処理は見付けられない。見付けても変換は止めず、一覧にして返す。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::ast::ast::{
	Argument, CallExpression, ExportAllDeclaration, ExportFromDeclaration, Expression,
	IdentifierReference, ImportDeclaration, ImportExpression, NewExpression, StringLiteral,
};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use serde_json::Value;

use crate::barrel;
use crate::resolve::{file_of, local_file, source_type};

/// 1 パッケージについて見付けた内容。
#[derive(Clone, Debug, PartialEq)]
pub struct PackageReport {
	pub name: String,
	pub version: String,
	/// 内容と、最初に見付けたファイル。
	pub findings: Vec<(String, String)>,
}

/// `ids` のうち npm パッケージのファイルを調べ、気になる点があるパッケージだけを返す。
pub(crate) fn inspect<'i>(root: &Path, ids: impl Iterator<Item = &'i str>) -> Vec<PackageReport> {
	let mut packages: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
	let mut seen = HashSet::new();

	for id in ids {
		let Some(folder) = package_folder(id) else {
			continue;
		};

		if !seen.insert(file_of(id)) {
			continue;
		}

		let Some(source) = local_file(root, id)
			.ok()
			.and_then(|path| fs::read_to_string(path).ok())
		else {
			continue;
		};
		let found = packages.entry(folder).or_default();

		for finding in scan(file_of(id), &source) {
			found
				.entry(finding)
				.or_insert_with(|| file_of(id).to_string());
		}
	}

	packages
		.into_iter()
		.filter_map(|(folder, mut found)| {
			let manifest: Value = local_file(root, &format!("{folder}/package.json"))
				.ok()
				.and_then(|path| fs::read_to_string(path).ok())
				.and_then(|text| serde_json::from_str(&text).ok())
				.unwrap_or_default();

			for name in ["preinstall", "install", "postinstall"] {
				if let Some(command) = manifest["scripts"][name].as_str() {
					found.insert(
						format!("runs a {name} script on install: {command}"),
						format!("{folder}/package.json"),
					);
				}
			}

			let fallback = folder.rsplit_once("node_modules/").map_or(folder, |p| p.1);

			(!found.is_empty()).then(|| PackageReport {
				name: manifest["name"].as_str().unwrap_or(fallback).to_string(),
				version: manifest["version"].as_str().unwrap_or("?").to_string(),
				findings: found.into_iter().collect(),
			})
		})
		.collect()
}

/// id が入っているパッケージのフォルダー。
fn package_folder(id: &str) -> Option<&str> {
	if !barrel::is_package(id) {
		return None;
	}

	let start = id.rfind("node_modules/")? + "node_modules/".len();
	let segments = if id[start..].starts_with('@') { 2 } else { 1 };
	let (end, _) = id[start..].match_indices('/').nth(segments - 1)?;

	Some(&id[..start + end])
}

/// 1 ファイルの気になる点。
fn scan(file: &str, source: &str) -> BTreeSet<String> {
	let allocator = Allocator::default();
	let Ok(source_type) = source_type(file) else {
		return BTreeSet::new();
	};
	let mut program = Parser::new(&allocator, source, source_type).parse().program;
	let mut scanner = Scanner::default();

	// アプリに入らない開発用の分岐は調べない。
	crate::environment::prune(&allocator, &mut program);
	scanner.visit_program(&program);

	// 通信しないパッケージの、説明用の URL は知らせない。
	if scanner.is_networking {
		let hosts: Vec<&str> = scanner.hosts.iter().map(String::as_str).collect();
		let to = if hosts.is_empty() {
			String::new()
		} else {
			format!(" (URLs in the code: {})", hosts.join(", "))
		};

		scanner.found.insert(format!("uses the network{to}"));
	}

	scanner.found
}

#[derive(Default)]
struct Scanner {
	found: BTreeSet<String>,
	hosts: BTreeSet<String>,
	is_networking: bool,
}

impl Scanner {
	/// 読み込む指定子を調べる。
	fn module(&mut self, specifier: &str) {
		let name = specifier.strip_prefix("node:").unwrap_or(specifier);
		let base = name.split('/').next().unwrap_or(name);

		match base {
			"child_process" | "cluster" | "worker_threads" | "vm" => {
				self.found
					.insert(format!("expects to run processes or code ({name})"));
			}
			"fs" => {
				self.found
					.insert("expects to access files (fs)".to_string());
			}
			"http" | "https" | "net" | "tls" | "dgram" | "dns" => self.is_networking = true,
			// パッケージが端末の機能を直接読み込む場合。
			"ruvo"
				if !matches!(
					name,
					"ruvo/react" | "ruvo/react-native" | "ruvo/solid" | "ruvo/solid-store"
				) =>
			{
				self.found.insert(format!("uses device features ({name})"));
			}
			_ => {}
		}
	}

	/// 呼び出す関数の名前を調べる。
	fn call(&mut self, callee: &Expression) {
		let name = match callee.without_parentheses() {
			Expression::Identifier(name) => name.name.as_str(),
			Expression::StaticMemberExpression(member) => {
				let is_global = matches!(&member.object, Expression::Identifier(object)
					if matches!(object.name.as_str(), "globalThis" | "window" | "self" | "global" | "navigator"));

				if !is_global {
					return;
				}

				member.property.name.as_str()
			}
			_ => return,
		};

		match name {
			"eval" | "Function" => {
				self.found
					.insert("runs code built from strings (eval / Function)".to_string());
			}
			"fetch" | "XMLHttpRequest" | "WebSocket" | "EventSource" | "sendBeacon" => {
				self.is_networking = true;
			}
			_ => {}
		}
	}
}

impl<'a> Visit<'a> for Scanner {
	/// 呼び出しと、`require` の指定子。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		self.call(&call.callee);

		if matches!(&call.callee, Expression::Identifier(name) if name.name == "require")
			&& let Some(Argument::StringLiteral(text)) = call.arguments.first()
		{
			self.module(text.value.as_str().unwrap_or_default());
		}

		walk::walk_call_expression(self, call);
	}

	/// `new Function(...)` と `new WebSocket(...)`。
	fn visit_new_expression(&mut self, new: &NewExpression<'a>) {
		self.call(&new.callee);
		walk::walk_new_expression(self, new);
	}

	/// アプリと本体をつなぐ内部の値への参照。
	fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
		if identifier.name.starts_with("__ruvo") {
			self.found
				.insert("touches Ruvo internals (__ruvo...)".to_string());
		}
	}

	/// コードに書かれた接続先。
	fn visit_string_literal(&mut self, literal: &StringLiteral<'a>) {
		let text = literal.value.as_str().unwrap_or_default();
		let rest = ["http://", "https://", "ws://", "wss://"]
			.iter()
			.find_map(|scheme| text.strip_prefix(scheme));
		let host = rest.and_then(|rest| rest.split(['/', '?', '#']).next());

		if let Some(host) = host.filter(|host| host.contains('.'))
			&& !host.ends_with("w3.org")
			&& self.hosts.len() < 5
		{
			self.hosts.insert(host.to_string());
		}
	}

	/// `import` 文。
	fn visit_import_declaration(&mut self, import: &ImportDeclaration<'a>) {
		self.module(import.source.value.as_str().unwrap_or_default());
	}

	/// `export { a } from "x"`。
	fn visit_export_from_declaration(&mut self, export: &ExportFromDeclaration<'a>) {
		self.module(export.source.value.as_str().unwrap_or_default());
	}

	/// `export * from "x"`。
	fn visit_export_all_declaration(&mut self, export: &ExportAllDeclaration<'a>) {
		self.module(export.source.value.as_str().unwrap_or_default());
	}

	/// `import("x")`。
	fn visit_import_expression(&mut self, import: &ImportExpression<'a>) {
		if let Expression::StringLiteral(text) = &import.source {
			self.module(text.value.as_str().unwrap_or_default());
		}

		walk::walk_import_expression(self, import);
	}
}
