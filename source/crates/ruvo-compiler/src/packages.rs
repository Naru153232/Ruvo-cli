//! `node_modules` にある npm パッケージの import を解決する。
//!
//! プロジェクトの中の `node_modules` だけを探す。ES モジュールの入口を優先し、
//! なければ CommonJS の入口を使う。

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::resolve::{join, local_file, probe};

/// `exports` で選ぶ条件。ES モジュールの入口がなければ CommonJS の `require` を使う。
/// `solid` は、DOM を直接作るコードへ変換する前の JSX を指す。
/// `browser` は、Node.js の機能を使わない版を選ぶために `import` より先にする。
const CONDITIONS: [&str; 6] = ["ruvo", "solid", "browser", "import", "require", "default"];

/// `importer` に近い `node_modules` から順に `specifier` を探して id を返す。
pub(crate) fn resolve(root: &Path, importer: &str, specifier: &str) -> Result<String, String> {
	let (name, subpath) = split(specifier).ok_or_else(|| missing(specifier))?;
	let mut dirs: Vec<&str> = importer.split('/').collect();

	while dirs.pop().is_some() {
		let mut parts = dirs.clone();

		parts.extend(["node_modules", name]);
		let package = parts.join("/");

		if root.join(&package).is_dir() {
			return in_package(root, &package, subpath, specifier);
		}
	}

	Err(missing(specifier))
}

/// 見つからないときの説明。
fn missing(specifier: &str) -> String {
	format!("cannot find \"{specifier}\" in node_modules")
}

/// パッケージ名と、その中のパスに分ける。`@scope/name` は 2 区切りが名前。
fn split(specifier: &str) -> Option<(&str, &str)> {
	let segments = if specifier.starts_with('@') { 2 } else { 1 };
	let end = specifier
		.match_indices('/')
		.nth(segments - 1)
		.map_or(specifier.len(), |(i, _)| i);
	let name = &specifier[..end];
	let complete = name.split('/').count() == segments
		&& name
			.split('/')
			.all(|part| !matches!(part, "" | "." | ".." | "@"))
		&& !specifier.contains([':', '\\']);

	(complete && !name.is_empty()).then(|| (name, specifier[end..].trim_start_matches('/')))
}

/// パッケージのディレクトリ `package` の中で `subpath` が指すファイル。
fn in_package(
	root: &Path,
	package: &str,
	subpath: &str,
	specifier: &str,
) -> Result<String, String> {
	let metadata = format!("{package}/package.json");
	let manifest: Value = if root
		.join(&metadata)
		.try_exists()
		.map_err(|e| e.to_string())?
	{
		match fs::read_to_string(local_file(root, &metadata)?) {
			Ok(text) => serde_json::from_str(&text)
				.map_err(|e| format!("invalid {package}/package.json: {e}"))?,
			Err(error) => return Err(format!("cannot read {metadata}: {error}")),
		}
	} else {
		Value::Null
	};
	let inside = |path: &str| {
		join(package, path)
			.filter(|base| base.starts_with(&format!("{package}/")) || base == package)
			.ok_or_else(|| format!("\"{path}\" points outside {package}"))
	};
	let found = match manifest.get("exports") {
		// `exports` があるパッケージは、書かれた入口だけを公開する。
		Some(exports) if !exports.is_null() => {
			let target = exported(exports, subpath)
				.ok_or_else(|| format!("\"{specifier}\" is not listed in the package's exports"))?;
			let file = inside(&target)?;

			root.join(&file).is_file().then_some(file)
		}
		_ if !subpath.is_empty() => probe(root, &inside(subpath)?),
		_ => {
			let main = ["browser", "module", "main"]
				.iter()
				.find_map(|key| manifest.get(key)?.as_str());

			probe(root, &inside(main.unwrap_or("index"))?)
		}
	};

	let found = found.ok_or_else(|| missing(specifier))?;

	Ok(substituted(root, package, &manifest, &found).unwrap_or(found))
}

/// パッケージ内の `importer` が読む `target` を、`browser` の指定で置き換える。
/// `target` はパッケージ名か、解決済みのファイルの id。
pub(crate) fn replaced(root: &Path, importer: &str, target: &str) -> Option<String> {
	let mut folder = importer;

	while let Some((parent, _)) = folder.rsplit_once('/') {
		folder = parent;

		if folder.ends_with("node_modules") {
			return None;
		}

		let metadata = format!("{folder}/package.json");
		let Ok(path) = local_file(root, &metadata) else {
			continue;
		};
		let manifest: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;

		// 中の `{"type": "module"}` だけの package.json は、パッケージの境目ではない。
		if manifest.get("name").is_none() {
			continue;
		}

		return substituted(root, folder, &manifest, target);
	}

	None
}

/// `browser` の対応表にある置き換え先。`false` は中身のないモジュールにする。
fn substituted(root: &Path, package: &str, manifest: &Value, target: &str) -> Option<String> {
	let map = manifest.get("browser")?.as_object()?;
	let value = map.iter().find_map(|(key, value)| {
		let is_match = match key.strip_prefix("./") {
			Some(path) => probe(root, &join(package, path)?).as_deref() == Some(target),
			None => key == target,
		};

		is_match.then_some(value)
	})?;

	match value {
		Value::Bool(false) => Some(crate::builtins::EMPTY.to_string()),
		Value::String(path) if path.starts_with('.') => probe(root, &join(package, path)?),
		Value::String(name) => resolve(root, &format!("{package}/package.json"), name).ok(),
		_ => None,
	}
}

/// `#` で始まる名前を、`importer` を含むパッケージの `imports` から探す。
pub(crate) fn internal(root: &Path, importer: &str, specifier: &str) -> Result<String, String> {
	let missing = || format!("\"{specifier}\" is not listed in the package's imports");
	let mut folder = importer;

	loop {
		folder = folder.rsplit_once('/').map_or("", |(parent, _)| parent);
		let metadata = join(folder, "package.json").ok_or_else(missing)?;
		let manifest: Option<Value> = local_file(root, &metadata)
			.ok()
			.and_then(|path| fs::read_to_string(path).ok())
			.and_then(|text| serde_json::from_str(&text).ok());

		if let Some(imports) = manifest.as_ref().and_then(|value| value.get("imports")) {
			let target = imports
				.as_object()
				.and_then(|paths| matching(paths, specifier))
				.ok_or_else(missing)?;

			return if target.starts_with("./") {
				join(folder, &target)
					.and_then(|id| probe(root, &id))
					.ok_or_else(missing)
			} else {
				crate::resolve::resolve(root, &metadata, &target)
			};
		}

		if folder.is_empty() || manifest.is_some_and(|value| value.get("name").is_some()) {
			return Err(missing());
		}
	}
}

/// `exports` の中で `subpath` に対応するファイル。`./a/*` の形にも対応する。
fn exported(exports: &Value, subpath: &str) -> Option<String> {
	let key = if subpath.is_empty() {
		".".to_string()
	} else {
		format!("./{subpath}")
	};
	let paths = exports
		.as_object()
		.filter(|map| map.keys().all(|k| k.starts_with('.')));
	let Some(paths) = paths else {
		return (key == ".").then(|| condition(exports)).flatten();
	};

	matching(paths, &key)
}

/// `key` と同じか、`*` を含む指定に当たるものを選ぶ。
fn matching(paths: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
	if let Some(value) = paths.get(key) {
		return condition(value);
	}

	// 前半が長い指定ほど優先する。
	paths
		.iter()
		.filter_map(|(pattern, value)| {
			let (head, tail) = pattern.split_once('*')?;
			let middle = key.strip_prefix(head)?.strip_suffix(tail)?;

			Some((head.len(), condition(value)?.replace('*', middle)))
		})
		.max_by_key(|(length, _)| *length)
		.map(|(_, target)| target)
}

/// 条件の入れ子をたどって、使うファイルを選ぶ。
fn condition(value: &Value) -> Option<String> {
	match value {
		Value::String(path) => Some(path.clone()),
		Value::Array(items) => items.iter().find_map(condition),
		// JSON のキーの順は保たれないので、`default` が最後になる順で探す。
		Value::Object(map) => CONDITIONS
			.iter()
			.filter_map(|name| map.get(*name))
			.find_map(condition),
		_ => None,
	}
}
