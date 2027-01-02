//! `ruvo update` の npm の依存の更新と、版が変わったパッケージの一覧。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::Result;
use serde_json::Value;

use crate::deps;
use crate::package_manager as manager;

/// JSON のファイルを読む。読めなければ `None`。
fn json(path: &Path) -> Option<Value> {
	serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// package.json に書かれた依存の名前と版の指定。
fn specs(root: &Path) -> Vec<(String, String)> {
	let Some(package) = json(&root.join("package.json")) else {
		return Vec::new();
	};

	["dependencies", "devDependencies", "optionalDependencies"]
		.iter()
		.filter_map(|group| package[group].as_object())
		.flat_map(|group| group.iter())
		.map(|(name, spec)| (name.clone(), spec.as_str().unwrap_or_default().to_owned()))
		.collect()
}

/// package.json に書かれた依存の名前。
fn declared(root: &Path) -> Vec<String> {
	specs(root).into_iter().map(|(name, _)| name).collect()
}

/// 公開の npm ではない取得先を使う設定があるか。あるときは、最新版を自分では調べない。
fn custom_registry(root: &Path) -> bool {
	let home = std::env::home_dir();
	let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());

	root.ancestors()
		.chain(home.as_deref())
		.flat_map(|folder| {
			[
				".npmrc",
				"bunfig.toml",
				".bunfig.toml",
				".yarnrc",
				".yarnrc.yml",
			]
			.map(|name| folder.join(name))
		})
		.filter_map(|path| fs::read_to_string(path).ok())
		.any(|text| {
			// `//registry.npmjs.org/:_authToken` のような認証の行は、取得先を変えない。
			text.lines().any(|line| {
				line.trim_start().starts_with("registry")
					|| [
						":registry",
						"npmRegistryServer",
						"npmScopes",
						"install.scopes",
					]
					.iter()
					.any(|word| line.contains(word))
			})
		})
}

/// パッケージの最新版。調べられなければ `None`。
fn latest(names: &[&str]) -> Option<Value> {
	let _progress = manager::Progress::start();
	let output = Command::new("node")
		.args(["-e", include_str!("latest.cjs")])
		.args(names)
		.stderr(Stdio::null())
		.output()
		.ok()
		.filter(|output| output.status.success())?;

	serde_json::from_slice(&output.stdout).ok()
}

/// 道具を動かさなくても、直接の依存が新しくならないと分かるか。分からなければ false。
///
/// `ruvo` は SDK の更新で扱う。版を固定した依存と手元の依存は、npm に尋ねない。
fn up_to_date(root: &Path) -> bool {
	if custom_registry(root) {
		return false;
	}

	let installed = installed(root);
	let mut asked = Vec::new();

	for (name, spec) in specs(root) {
		let local = ["file:", "link:", "workspace:"]
			.iter()
			.any(|prefix| spec.starts_with(prefix));

		if name == "ruvo" || local {
			continue;
		}

		let Some(version) = installed.get(&name) else {
			return false;
		};

		// 別名や URL、git の指定は、道具に任せる。
		if spec.contains(':') || spec.contains('/') {
			return false;
		}

		if deps::number(&spec).is_none() {
			asked.push((name, version));
		} else if spec != *version {
			return false;
		}
	}

	if asked.is_empty() {
		return true;
	}

	let names: Vec<&str> = asked.iter().map(|(name, _)| name.as_str()).collect();

	latest(&names).is_some_and(|latest| {
		asked
			.iter()
			.all(|(name, version)| latest[name.as_str()] == version.as_str())
	})
}

/// 入っている依存の版。ワークスペースでは、親のフォルダーにまとめて置かれる。
pub fn installed(root: &Path) -> BTreeMap<String, String> {
	declared(root)
		.into_iter()
		.filter_map(|name| {
			let version = root.ancestors().find_map(|folder| {
				let package = json(&folder.join("node_modules").join(&name).join("package.json"))?;

				package["version"].as_str().map(str::to_owned)
			})?;

			Some((name, version))
		})
		.collect()
}

/// package.json の版の範囲の中で、依存をすべて新しくする。
///
/// 道具の更新は通信が多いので、直接の依存が最新なら動かさない。`force` は、指定を書き換えて
/// ロックファイルを合わせる必要があるとき。
pub fn update_all(root: &Path, force: bool) -> Result<()> {
	let names = declared(root);

	if names.is_empty() || (!force && up_to_date(root)) {
		return Ok(());
	}

	let name = manager::select(root);
	let command = manager::update_command(name);
	let mut args = vec![command];

	// yarn 2 以降の `up` は範囲を超えて上げるので、`-R` で範囲の中にとどめる。
	if command == "up" {
		args.push("-R");
		args.extend(names.iter().map(String::as_str));
	}

	manager::run(root, name, &args)
}

/// 版が変わった依存を 1 行ずつにする。
pub fn changes(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<String> {
	after
		.iter()
		.filter_map(|(name, new)| match before.get(name) {
			Some(old) if old == new => None,
			Some(old) => Some(format!("{name} {old} → {new}")),
			None => Some(format!("{name} {new}")),
		})
		.collect()
}
