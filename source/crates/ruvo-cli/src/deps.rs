//! npm の依存が足りないときに、利用者の代わりにインストールする。
//!
//! SDK はこの CLI と同じ版にする。package.json に `"ruvoSdk": "cli"` があるアプリは、版を
//! CLI が管理する。利用者が版を指定したアプリは、書かれた版のまま使う。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::package_manager::{self as manager, has_lock, run};
use crate::pnp;

/// npm で配る SDK の名前。アプリは別名 `ruvo` で依存する。
const CORE: &str = "@ruvodev/core";
/// SDK の版を CLI が管理するアプリの、package.json の印。
pub const MARKER: &str = "ruvoSdk";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// この CLI と組になる SDK の依存の書き方。
pub fn sdk_spec() -> String {
	format!("npm:{CORE}@{VERSION}")
}

/// アプリの package.json。読めなければ `None`。
fn manifest(root: &Path) -> Option<Value> {
	let text = fs::read_to_string(root.join("package.json")).ok()?;

	serde_json::from_str(&text).ok()
}

/// package.json が TypeScript を依存に持つか調べる。持つなら、最初の実行で入る。
pub fn declares_typescript(root: &Path) -> bool {
	manifest(root).is_some_and(|package| {
		["dependencies", "devDependencies"]
			.iter()
			.any(|group| package[group]["typescript"].is_string())
	})
}

/// Ruvo のアプリで、まだ node_modules にない依存があるか調べる。
fn missing(root: &Path) -> bool {
	let Some(package) = manifest(root) else {
		return false;
	};

	if !package["dependencies"]["ruvo"].is_string() {
		return false;
	}

	let Ok(root) = root.canonicalize() else {
		return false;
	};

	["dependencies", "devDependencies"]
		.iter()
		.filter_map(|group| package[group].as_object())
		.flat_map(|group| group.keys())
		.any(|name| {
			// ワークスペースでは、親のフォルダーにまとめて置かれる。
			!root.ancestors().any(|folder| {
				folder
					.join("node_modules")
					.join(name)
					.join("package.json")
					.is_file()
			})
		})
}

/// CLI が SDK の版を決めるアプリか。
fn managed(package: &Value) -> bool {
	package[MARKER] == "cli"
}

/// git のクローンにあるソースか。その SDK は、公開されていない変更も含めて CLI と組になる。
fn is_clone(source: &Path) -> bool {
	!source.as_os_str().is_empty() && source.join(".git").exists()
}

/// 内容が違うときだけ書き、型検査の記録を無効にしない。
fn write_changed(path: &Path, bytes: &[u8]) -> Result<()> {
	if fs::read(path).ok().as_deref() != Some(bytes) {
		fs::write(path, bytes).with_context(|| format!("Cannot write {}", path.display()))?;
	}

	Ok(())
}

/// CLI と同じ版の SDK がソースにあれば、node_modules/ruvo に置いて true を返す。
///
/// package.json にはソースの場所を書かない。リンクは利用者が張ったものなので触らない。
fn provide_sdk(root: &Path, source: &Path) -> Result<bool> {
	if source.as_os_str().is_empty() {
		return Ok(false);
	}

	let sdk = source.join("packages/ruvo");
	let Some(mut package) = manifest(&sdk).filter(|package| package["version"] == VERSION) else {
		return Ok(false);
	};
	let modules = root.join("node_modules");
	let target = modules.join("ruvo");

	if [&modules, &target, &target.join("src")]
		.iter()
		.any(|path| path.is_symlink())
	{
		return Ok(true);
	}

	// 公開する package.json と同じ形にする。起動役と開発用の項目は入れない。
	if let Some(fields) = package.as_object_mut() {
		for key in ["bin", "scripts", "devDependencies"] {
			fields.remove(key);
		}

		fields.insert("name".to_owned(), CORE.into());
	}

	if let Some(exports) = package["exports"].as_object_mut() {
		exports.remove("./bin/ruvo.mjs");
	}

	sync_sources(&sdk.join("src"), &target.join("src"))?;

	write_changed(
		&target.join("package.json"),
		&serde_json::to_vec_pretty(&package)?,
	)?;
	Ok(true)
}

/// SDK のソースをフォルダーごと写し、前の版にだけあったファイルを消す。
fn sync_sources(from: &Path, to: &Path) -> Result<()> {
	let mut names = Vec::new();

	fs::create_dir_all(to)?;

	for entry in fs::read_dir(from)? {
		let entry = entry?;
		let target = to.join(entry.file_name());
		let kind = entry.file_type()?;

		if kind.is_dir() {
			// リンクは利用者が張ったものなので、先には書かない。
			if !target.is_symlink() {
				sync_sources(&entry.path(), &target)?;
			}
		} else if kind.is_file() {
			write_changed(&target, &fs::read(entry.path())?)?;
		} else {
			continue;
		}

		names.push(entry.file_name());
	}

	for entry in fs::read_dir(to)? {
		let entry = entry?;

		if names.contains(&entry.file_name()) {
			continue;
		}

		if entry.file_type()?.is_file() {
			fs::remove_file(entry.path())?;
		} else if entry.file_type()?.is_dir() {
			fs::remove_dir_all(entry.path())?;
		}
	}

	Ok(())
}

/// package.json の SDK の依存をこの CLI の版にする。ほかの行と並び順は変えない。
fn pin_sdk(root: &Path) -> Result<()> {
	let path = root.join("package.json");
	let mut text = fs::read_to_string(&path).context("Cannot read package.json")?;
	let package: Value = serde_json::from_str(&text).context("package.json is not valid JSON")?;

	if let Some(spec) = package["dependencies"]["ruvo"].as_str() {
		text = text.replace(&format!("\"{spec}\""), &format!("\"{}\"", sdk_spec()));
	}

	if !managed(&package)
		&& let Some(at) = text.find('{')
	{
		text.insert_str(at + 1, &format!("\n\t\"{MARKER}\": \"cli\","));
	}

	write_changed(&path, text.as_bytes())
}

/// package-lock.json の SDK を、この CLI の版に合わせる。公開前の版は npm で解決できないので
/// 直接書き換える。合わせるロックファイルがなければ false。
fn sync_npm_lock(root: &Path) -> Result<bool> {
	let path = root.join("package-lock.json");
	let Ok(text) = fs::read_to_string(&path) else {
		return Ok(false);
	};
	let mut lock: Value =
		serde_json::from_str(&text).context("package-lock.json is not valid JSON")?;

	if !lock["packages"][""]["dependencies"]["ruvo"].is_string() {
		return Ok(false);
	}

	lock["packages"][""]["dependencies"]["ruvo"] = sdk_spec().into();
	lock["packages"]["node_modules/ruvo"] =
		serde_json::json!({ "name": CORE, "version": VERSION, "license": "MIT" });
	let mut bytes = serde_json::to_vec_pretty(&lock)?;

	bytes.push(b'\n');
	write_changed(&path, &bytes)?;
	Ok(true)
}

/// クローンの SDK の版に、依存の指定とロックファイルを合わせる。
fn pin_clone(root: &Path, source: &Path) -> Result<bool> {
	pin_sdk(root)?;
	let provided = provide_sdk(root, source)?;
	let name = manager::select(root);

	// ほかの形式は道具に任せる。公開前の版では失敗するので、知らせて続ける。
	if provided && !(name == "npm" && sync_npm_lock(root)?) && has_lock(root) {
		if let Err(error) = run(root, name, &["install"]) {
			eprintln!("Could not update the lock file: {error:#}");
		}

		provide_sdk(root, source)?;
	}

	Ok(provided)
}

/// 管理しているアプリの SDK の版が、この CLI より古いか。
fn pinned_older(package: &Value) -> bool {
	package["dependencies"]["ruvo"]
		.as_str()
		.and_then(|spec| number(spec.strip_prefix("npm:@ruvodev/core@")?))
		.zip(number(VERSION))
		.is_some_and(|(pinned, cli)| pinned < cli)
}

/// 依存が足りなければインストールする。`RUVO_NO_INSTALL` を指定すると何もしない。
pub fn ensure_installed(root: &Path, source: &Path) -> Result<()> {
	if std::env::var_os("RUVO_NO_INSTALL").is_some() {
		return Ok(());
	}

	// yarn の PnP は、入れた後と `yarn add` の後に node_modules へ写す。
	// package.json を直しただけのときは写せないので、先の失敗は入れた後にもう一度確かめる。
	let _ = pnp::link(root);
	install_missing(root, source)?;
	pnp::link(root)
}

/// クローンの SDK を置き、足りない依存を入れる。
fn install_missing(root: &Path, source: &Path) -> Result<()> {
	let package = manifest(root);
	let is_managed = package.as_ref().is_some_and(managed);

	// クローンから使う CLI は、公開先の有無や古さに関係なく、手元の SDK を使う。
	if is_managed && is_clone(source) {
		if package.as_ref().is_some_and(pinned_older) {
			pin_clone(root, source)?;
		} else {
			provide_sdk(root, source)?;
		}
	}

	if !missing(root) {
		return Ok(());
	}

	let name = manager::select(root);

	eprintln!("Installing the dependencies of the app with {name}");
	let Err(error) = run(root, name, &["install"]) else {
		return Ok(());
	};

	// 権限がなければ、もう一度入れても同じなので、直し方を知らせて終える。
	if let Some(problem) = manager::permission_problem(root) {
		return Err(error.context(problem));
	}

	let wants_this =
		manifest(root).is_some_and(|package| package["dependencies"]["ruvo"] == sdk_spec());

	// 公開前の版やオフラインでは、CLI に付くソースの SDK を置いてから、残りをもう一度入れる。
	if wants_this && provide_sdk(root, source)? {
		return run(root, name, &["install"]);
	}

	Err(error.context(format!(
		"Could not install ruvo {VERSION}, the SDK that matches this CLI. Check the network and try again, or install a published CLI with npm install -g @ruvodev/cli@latest"
	)))
}

/// 自動の更新は、通信できないときに長く待たない。
const QUICK: [&str; 2] = ["--fetch-retries=0", "--fetch-timeout=5000"];

/// この CLI の版の SDK を入れる。`limits` は npm に渡す待ち時間の指定。
fn install_sdk(root: &Path, limits: &[&str]) -> Result<()> {
	let name = manager::select(root);
	let add = if name == "npm" { "install" } else { "add" };

	let spec = format!("ruvo@{}", sdk_spec());
	let mut args = vec![add, "-E", &spec];

	if name == "npm" {
		args.extend_from_slice(limits);
	}

	run(root, name, &args).map_err(|error| match manager::permission_problem(root) {
		Some(problem) => error.context(problem),
		None => error,
	})
}

/// アプリの SDK をこの CLI の版にし、以後も CLI の版に合わせる。
pub fn upgrade_sdk(root: &Path, source: &Path) -> Result<()> {
	if is_clone(source) {
		ensure!(
			pin_clone(root, source)?,
			"The SDK in the Ruvo source is not version {VERSION}"
		);
		return Ok(());
	}

	install_sdk(root, &[])?;
	pin_sdk(root)?;
	pnp::link(root)
}

/// `x.y.z` の版を数の組にする。
fn number(version: &str) -> Option<[u32; 3]> {
	let mut parts = version.split('.').map(str::parse);
	let number = [
		parts.next()?.ok()?,
		parts.next()?.ok()?,
		parts.next()?.ok()?,
	];

	Some(number)
}

/// CLI を更新した後、版を CLI が管理するアプリと `@latest` で依存するアプリの SDK が古ければ入れ直す。
///
/// 通信できなくても、今の SDK のまま続ける。
pub fn update_sdk(root: &Path, source: &Path) {
	if ["RUVO_NO_INSTALL", "RUVO_NO_UPDATE"]
		.iter()
		.any(|name| std::env::var_os(name).is_some())
	{
		return;
	}

	let is_managed = manifest(root).as_ref().is_some_and(managed);
	let follows_latest = manifest(root).is_some_and(|package| {
		package["dependencies"]["ruvo"]
			.as_str()
			.is_some_and(|spec| spec.ends_with("@latest"))
	});
	let installed = fs::read_to_string(root.join("node_modules/ruvo/package.json"))
		.ok()
		.and_then(|text| serde_json::from_str::<Value>(&text).ok())
		.and_then(|package| number(package["version"].as_str()?));
	let outdated = installed
		.zip(number(env!("CARGO_PKG_VERSION")))
		.is_some_and(|(installed, cli)| installed < cli);

	if !(is_managed || follows_latest) || !outdated {
		return;
	}

	if is_managed {
		eprintln!("Updating the ruvo SDK of the app");

		match install_sdk(root, &QUICK) {
			Ok(()) => {
				relink(root);
				fetch_crates(source);
			}
			Err(error) => eprintln!("Could not update the SDK: {error:#}"),
		}

		return;
	}

	let name = manager::select(root);
	let mut update = vec![manager::update_command(name), "ruvo"];

	if name == "npm" {
		update.extend_from_slice(&QUICK);
	}

	eprintln!("Updating the ruvo SDK of the app");

	match run(root, name, &update) {
		// 次にオフラインでビルドできるように、新しい版が使うクレートも取得する。
		Ok(()) => {
			relink(root);
			fetch_crates(source);
		}
		Err(error) => eprintln!("Could not update the SDK: {error:#}"),
	}
}

/// 自動の更新の後に PnP の写しをそろえる。失敗しても続ける。
fn relink(root: &Path) {
	if let Err(error) = pnp::link(root) {
		eprintln!("Could not update the SDK: {error:#}");
	}
}

/// ホストのビルドに使うクレートと Rust を先に取得し、後はオフラインでもビルドできるようにする。
///
/// 失敗しても続ける。足りない分は、オンラインのときのビルドで取得される。
pub fn fetch_crates(source: &Path) {
	if std::env::var_os("RUVO_NO_INSTALL").is_some() {
		return;
	}

	let source = if source.as_os_str().is_empty() {
		sdk_source()
	} else {
		Ok(source.to_owned())
	};
	let Ok(source) = source else {
		return;
	};

	if !source.join("Cargo.lock").is_file() {
		return;
	}

	let fetched = Command::new("cargo")
		.args(["fetch", "--locked"])
		.env("CARGO_NET_RETRY", "0")
		.current_dir(&source)
		.stdout(Stdio::from(io::stderr()))
		.status()
		.is_ok_and(|status| status.success());

	if !fetched {
		eprintln!("Could not download everything. The first build needs a network connection");
	}
}

/// npm 版の本体に Ruvo のソースが渡されていないとき、同じ版を取得して場所を返す。
pub fn sdk_source() -> Result<PathBuf> {
	let version = env!("CARGO_PKG_VERSION");
	let folder = crate::cache::ruvo_home()?.join("sdk").join(version);
	let source = folder.join("node_modules/@ruvodev/source");

	if !source.join("packages/ruvo/src/index.ts").is_file() {
		let package = format!("@ruvodev/source@{version}");

		fs::create_dir_all(&folder)?;
		eprintln!("Downloading the Ruvo SDK {version}");

		let name = manager::any();

		if name == "npm" {
			run(&folder, name, &["install", "--prefix", ".", &package])?;
		} else {
			// 上のフォルダーのプロジェクトに入らないように、ここを一つのプロジェクトにする。
			write_changed(&folder.join("package.json"), b"{ \"private\": true }\n")?;

			if name == "yarn" && !folder.join("yarn.lock").is_file() {
				fs::write(folder.join("yarn.lock"), "")?;
			}

			// ここは CLI の保存場所なので、yarn 2 以降でも node_modules に入れる。
			manager::run_with(
				&folder,
				name,
				&["add", &package],
				&[("YARN_NODE_LINKER", "node-modules")],
			)?;
		}
	}

	Ok(source)
}
