//! npm の依存が足りないときに、利用者の代わりにインストールする。
//!
//! SDK はこの CLI と同じ版にする。package.json に `"ruvoSdk": "cli"` があるアプリは、版を
//! CLI が管理する。開発版を使うときは公式 SDK の写しにも同じ内容を反映する。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::package_manager::{self as manager, has_lock, run};
use crate::pnp;

mod manifest_edit;
mod project_sdk;
use manifest_edit::pin_sdk;

/// npm で配る SDK の名前。アプリは別名 `ruvo` で依存する。
const CORE: &str = "@ruvodev/core";
/// SDK の版を CLI が管理するアプリの、package.json の印。
pub const MARKER: &str = "ruvoSdk";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// この CLI と組になる SDK の依存の書き方。
pub fn sdk_spec() -> String {
	format!("npm:{CORE}@{VERSION}")
}

/// クローンの CLI が書く依存の指定。
///
/// この版は npm にないことがあるので、公開済みでこの版以下の最新を範囲で指定する。
/// node_modules には手元の SDK を置く。
fn clone_spec() -> String {
	format!("npm:{CORE}@<={VERSION}")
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

	if !["dependencies", "devDependencies"]
		.iter()
		.any(|group| package[group]["ruvo"].is_string() || package[group][CORE].is_string())
	{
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
pub fn is_clone(source: &Path) -> bool {
	!source.as_os_str().is_empty() && source.join(".git").exists()
}

/// 内容が違うときだけ書き、型検査の記録を無効にしない。
fn write_changed(path: &Path, bytes: &[u8]) -> Result<()> {
	if path.is_symlink() || fs::read(path).ok().as_deref() == Some(bytes) {
		return Ok(());
	}
	// pnpm / bun が共有するハードリンクの元のファイルを変更しない。
	let mut copy =
		tempfile::NamedTempFile::new_in(path.parent().context("Missing SDK directory")?)?;
	copy.write_all(bytes)?;
	copy.persist(path)
		.with_context(|| format!("Cannot write {}", path.display()))?;
	Ok(())
}

/// CLI と同じ版の SDK がソースにあれば、node_modules/ruvo に置いて true を返す。
///
/// package.json にはソースの場所を書かない。リンクは利用者が張ったものなので触らない。
fn provide_sdk(root: &Path, source: &Path) -> Result<bool> {
	provide_at(root, source, "ruvo")
}

/// 依存の別名とパッケージ名の両方で、開発中の値を同じ場所から読む。
fn provide_at(root: &Path, source: &Path, name: &str) -> Result<bool> {
	if source.as_os_str().is_empty() {
		return Ok(false);
	}

	let sdk = source.join("packages/ruvo");
	let Some(mut package) = manifest(&sdk).filter(|package| package["version"] == VERSION) else {
		return Ok(false);
	};
	let modules = root.join("node_modules");
	let target = modules.join(name);

	if (name == CORE && modules.join("@ruvodev").is_symlink())
		|| [
			&modules,
			&target,
			&target.join("src"),
			&target.join("package.json"),
		]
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
		if is_clone(source) {
			fields.insert(
				"ruvoDevelopment".to_owned(),
				env!("RUVO_VERSION_TEXT").into(),
			);
		}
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
	let mut names = std::collections::HashSet::new();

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

		names.insert(entry.file_name());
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

/// 明示した更新ではロックの同期まで必要。自動準備ではオフラインでも手元の SDK を使える。
enum CloneMode {
	ExplicitUpdate,
	Automatic,
}

/// アプリの依存の指定をクローン向けにし、手元の SDK を node_modules に置く。
///
/// ソースの SDK がこの CLI の版でなければ false。
fn pin_clone(root: &Path, source: &Path, mode: CloneMode) -> Result<bool> {
	if !manifest(&source.join("packages/ruvo")).is_some_and(|package| package["version"] == VERSION)
	{
		return Ok(false);
	}
	pin_sdk(root, &clone_spec())?;
	let provided = provide_sdk(root, source)?;

	if !provided || !has_lock(root) {
		return Ok(provided);
	}

	// install は途中で失敗したときも公開済みの版を置くことがある。結果を返す前に手元の版へ戻す。
	let install = run(root, manager::select(root), &["install"]);
	let restored = provide_sdk(root, source)?;

	if let Err(error) = install {
		match mode {
			CloneMode::ExplicitUpdate => {
				return Err(error).context("Could not update the lock file");
			}
			CloneMode::Automatic => eprintln!("Could not update the lock file: {error:#}"),
		}
	}

	Ok(restored)
}

/// アプリが直接依存している SDK を調べる。古いプロジェクトの ruvo も明示した更新の対象にする。
pub fn depends_on_package(root: &Path) -> bool {
	manifest(root).is_some_and(|package| {
		package["dependencies"]["ruvo"].is_string()
			|| project_sdk::dependencies(&package).next().is_some()
	})
}

/// 古い版が公開先にない場合も更新できるよう、依存を解決する前に SDK の指定を合わせる。
pub fn update_packages(root: &Path, source: &Path) -> Result<()> {
	let package = manifest(root).context("Cannot read package.json")?;
	let alias = (project_sdk::dependencies(&package).any(|dep| dep.name == "ruvo" && !dep.dev)
		|| package["dependencies"]["ruvo"]
			.as_str()
			.is_some_and(|s| number(s).is_some()))
		&& project_sdk::writable(root, "ruvo");
	let cloned = is_clone(source);
	let available = !cloned
		|| manifest(&source.join("packages/ruvo"))
			.is_some_and(|package| package["version"] == VERSION);
	let change = if available && alias {
		let wanted = if cloned { clone_spec() } else { sdk_spec() };

		manifest_edit::stage(root, &wanted)?
	} else {
		None
	};

	// 指定を書き換えたときは、ロックファイルを合わせるために必ず道具を動かす。
	if let Err(error) = crate::updates::update_all(root, change.is_some()) {
		if let Some(change) = change {
			change.restore().with_context(|| format!(
				"{error:#}. Could not restore the SDK entry. Check package.json and the lock file before retrying ruvo update"
			))?;
		}

		return Err(error).context("Check the lock file and retry ruvo update");
	}

	if !available {
		return Ok(());
	}
	if !cloned {
		// npm は開発版と同じ番号の公開版を入れ直さないことがある。
		project_sdk::restore_published(root, source, &package)?;
	}
	if alias {
		upgrade_sdk(root, source).context(
			"Dependencies were updated but the SDK update failed. Check package.json and the lock file, then retry ruvo update",
		)?;
	}
	// 開発依存や直接参照は、通常依存に別名を追加せず、宣言された場所を更新する。
	for dep in project_sdk::dependencies(&package) {
		if (dep.name == "ruvo" && !dep.dev) || !project_sdk::writable(root, dep.name) {
			continue;
		}
		if cloned {
			provide_at(root, source, dep.name)?;
		} else {
			install_sdk(root, dep.name, dep.dev, &[])?;
			pnp::link(root)?;
		}
	}

	Ok(())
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
	let is_managed = package.as_ref().is_some_and(project_sdk::manages_alias)
		&& project_sdk::writable(root, "ruvo");
	if let Some(package) = &package {
		project_sdk::sync(root, source, package)?;
	}

	// クローンから使う CLI は、公開先の有無や古さに関係なく、手元の SDK を使う。
	if is_managed && is_clone(source) {
		let outdated = package
			.as_ref()
			.and_then(|package| package["dependencies"]["ruvo"].as_str())
			.is_some_and(|spec| spec.starts_with("npm:@ruvodev/core@") && spec != clone_spec());

		if outdated {
			pin_clone(root, source, CloneMode::Automatic)?;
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
		// 道具は公開済みの版を入れるので、手元の SDK を置き直す。
		if is_managed && is_clone(source) {
			provide_sdk(root, source)?;
		}
		if let Some(package) = &package {
			project_sdk::sync(root, source, package)?;
		}
		return Ok(());
	};

	// 権限がなければ、もう一度入れても同じなので、直し方を知らせて終える。
	if let Some(problem) = manager::permission_problem(root) {
		return Err(error.context(problem));
	}

	let wants_this = manifest(root).is_some_and(|package| {
		let spec = &package["dependencies"]["ruvo"];

		*spec == sdk_spec() || *spec == clone_spec()
	});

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
fn install_sdk(root: &Path, dependency: &str, dev: bool, limits: &[&str]) -> Result<()> {
	let name = manager::select(root);
	let add = if name == "npm" { "install" } else { "add" };

	let spec = if dependency == CORE {
		format!("{CORE}@{VERSION}")
	} else {
		format!("ruvo@{}", sdk_spec())
	};
	let mut args = vec![add, "-E"];
	if dev {
		args.push("-D");
	}
	args.push(&spec);

	if name == "npm" {
		args.extend_from_slice(limits);
	}

	run(root, name, &args).map_err(|error| match manager::permission_problem(root) {
		Some(problem) => error.context(problem),
		None => error,
	})
}

/// アプリの SDK をこの CLI の版にし、以後も CLI の版に合わせる。
fn upgrade_sdk(root: &Path, source: &Path) -> Result<()> {
	if is_clone(source) {
		ensure!(
			pin_clone(root, source, CloneMode::ExplicitUpdate)?,
			"The SDK in the Ruvo source is not version {VERSION}"
		);
		return Ok(());
	}

	// すでに同じ版が入っていれば、通信しない。
	let current = manifest(root)
		.is_some_and(|package| package["dependencies"]["ruvo"] == sdk_spec())
		&& manifest(&root.join("node_modules/ruvo"))
			.is_some_and(|package| package["version"] == VERSION);

	if !current {
		install_sdk(root, "ruvo", false, &[])?;
	}

	pin_sdk(root, &sdk_spec())?;
	pnp::link(root)
}

/// `x.y.z` の版を数の組にする。
pub fn number(version: &str) -> Option<[u32; 3]> {
	let mut parts = version.split('.').map(str::parse);
	let number = [
		parts.next()?.ok()?,
		parts.next()?.ok()?,
		parts.next()?.ok()?,
	];

	Some(number)
}

/// 公開版への移行後は、直接指定された古い公式 SDK も CLI と同じ版にする。
/// 通信が失敗しても、手元の SDK で起動を続ける。
pub fn update_sdk(root: &Path, source: &Path) {
	if !project_sdk::enabled() || is_clone(source) {
		return;
	}
	let Some(package) = manifest(root) else {
		return;
	};

	if package.get(MARKER).is_some() && !managed(&package) {
		return;
	}
	let mut updated = false;
	for dep in project_sdk::dependencies(&package) {
		if !project_sdk::writable(root, dep.name) {
			continue;
		}
		let installed = manifest(&root.join("node_modules").join(dep.name))
			.and_then(|p| number(p["version"].as_str()?));
		let outdated = installed
			.zip(number(VERSION))
			.is_some_and(|(have, cli)| have < cli);
		// 開発版の SDK を先に写し終えた場合も、アプリの古い固定値とロックを更新する。
		let pin = dep
			.spec
			.strip_prefix("npm:@ruvodev/core@")
			.unwrap_or(dep.spec);
		let stale_pin = installed.is_some()
			&& ((pin.starts_with("<=") && managed(&package))
				|| number(pin)
					.zip(number(VERSION))
					.is_some_and(|(asked, cli)| asked < cli));
		if !outdated && !stale_pin {
			continue;
		}

		eprintln!("Updating the ruvo SDK of the app");
		let result =
			if !managed(&package) && (dep.spec == "latest" || dep.spec.ends_with("@latest")) {
				// 最新を追う指定は固定せず、パッケージ管理の道具に任せる。
				let name = manager::select(root);
				let mut args = vec![manager::update_command(name), dep.name];

				if name == "npm" {
					args.extend_from_slice(&QUICK);
				}
				run(root, name, &args)
			} else {
				install_sdk(root, dep.name, dep.dev, &QUICK)
			};
		match result {
			Ok(()) => updated = true,
			Err(error) => eprintln!("Could not update the SDK: {error:#}"),
		}
	}
	if updated {
		relink(root);
		fetch_crates(source);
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
