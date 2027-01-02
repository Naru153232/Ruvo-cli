//! 再公開だけで構成される SDK の窓口から、名前付き import の参照先を決める。
//! 公開名の別の一覧は持たず、型を除いた SDK の定義から一度だけ索引を作る。

use std::collections::HashMap;
use std::sync::LazyLock;

use oxc::allocator::Allocator;
use oxc::ast::ast::{ImportDeclarationSpecifier, ImportOrExportKind, Statement};
use oxc::parser::Parser;
use oxc::span::SourceType;

use super::SDK_SOURCES;
use crate::module::{declared_names, name_of};

type Exports = HashMap<String, &'static str>;

/// SDK の公開窓口と再公開先は埋め込み一覧に含まれるものだけを読む。
fn source(id: &str) -> Option<(&'static str, &'static str)> {
	SDK_SOURCES
		.iter()
		.find(|(name, _, _)| *name == id)
		.map(|(name, _, text)| (*name, *text))
}

/// 明示的な再公開は同じ名前の場合だけたどる。core の再公開先は core 自身にまとめる。
fn exports(id: &str) -> Option<Exports> {
	let (id, text) = source(id)?;
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, text, SourceType::ts()).parse();

	if !parsed.diagnostics.is_empty() {
		return None;
	}

	let mut names = Exports::new();

	for statement in &parsed.program.body {
		match statement {
			Statement::ExportFromDeclaration(export)
				if export.export_kind == ImportOrExportKind::Value =>
			{
				let (target, _) = source(export.source.value.as_str()?)?;

				for item in &export.specifiers {
					if item.export_kind == ImportOrExportKind::Type {
						continue;
					}

					let name = name_of(&item.exported);

					if id == "ruvo/core" {
						names.insert(name, id);
					} else if name_of(&item.local) == name {
						names.insert(name, target);
					}
				}
			}
			Statement::ExportAllDeclaration(export)
				if id == "ruvo"
					&& export.export_kind == ImportOrExportKind::Value
					&& export.exported.is_none()
					&& export.source.value.as_str() == Some("ruvo/core") =>
			{
				names.extend(exports("ruvo/core")?);
			}
			Statement::ExportDeclaration(export) if id == "ruvo/core" => {
				for name in declared_names(&export.declaration) {
					names.insert(name, id);
				}
			}
			_ => {}
		}
	}

	Some(names)
}

static ROOT: LazyLock<Option<Exports>> = LazyLock::new(|| exports("ruvo"));

/// 名前付き import の分割に使う索引を共有する。索引を作れなければ欠落と断定しない。
pub(crate) fn missing_export(name: &str) -> bool {
	ROOT.as_ref().is_some_and(|table| !table.contains_key(name))
}

/// 全体が必要な名前空間、未知の名前や別名による再公開では元のモジュールを残す。
fn implementation(source: &str, name: &ImportDeclarationSpecifier<'_>) -> Option<&'static str> {
	static DEVICE: LazyLock<Option<Exports>> = LazyLock::new(|| exports("ruvo/device"));
	static NATIVE: LazyLock<Option<Exports>> = LazyLock::new(|| exports("ruvo/react-native"));

	let ImportDeclarationSpecifier::ImportSpecifier(item) = name else {
		return None;
	};
	let table = match source {
		"ruvo" => &ROOT,
		"ruvo/device" => &DEVICE,
		"react-native" | "ruvo/react-native" => &NATIVE,
		_ => return None,
	};

	table.as_ref()?.get(&name_of(&item.imported)).copied()
}

/// 型を取り除いた後の名前付き import を実装ごとに分ける。
/// 名前空間、未知の公開名、再公開では元のモジュールを残す。
pub(crate) fn split_imports<'a>(
	allocator: &'a oxc::allocator::Allocator,
	program: &mut oxc::ast::ast::Program<'a>,
) {
	use oxc::allocator::{CloneIn, Vec as ArenaVec};
	let candidate = |s: &Statement| {
		matches!(s, Statement::ImportDeclaration(import)
		if matches!(
				import.source.value.as_str(),
				Some("ruvo" | "ruvo/device" | "react-native" | "ruvo/react-native")
			)
			&& import.with_clause.is_none())
	};

	if !program.body.iter().any(candidate) {
		return;
	}

	let new_body = ArenaVec::with_capacity_in(program.body.len(), &allocator);

	for statement in std::mem::replace(&mut program.body, new_body) {
		if candidate(&statement)
			&& let Statement::ImportDeclaration(import) = &statement
			&& let Some(source) = import.source.value.as_str()
			&& let Some(items) = &import.specifiers
			&& !items.is_empty()
			&& let Some(targets) = items
				.iter()
				.map(|item| implementation(source, item))
				.collect::<Option<Vec<_>>>()
		{
			// 画面の接続は従来どおり補間の前に一度行う。補間だけを使う場合も必要。
			let mut used = Vec::new();
			let init = (source == "ruvo").then_some("ruvo/core");

			for target in init.into_iter().chain(targets) {
				if used.contains(&target) {
					continue;
				}

				used.push(target);
				let mut part = import.clone_in(allocator);

				part.source.value = target.into();
				part.source.raw = None;

				if let Some(names) = &mut part.specifiers {
					names.retain(|item| implementation(source, item) == Some(target));

					if names.is_empty() {
						part.specifiers = None;
					}
				}

				program.body.push(Statement::ImportDeclaration(part));
			}
		} else {
			program.body.push(statement);
		}
	}
}

#[cfg(test)]
mod tests;
