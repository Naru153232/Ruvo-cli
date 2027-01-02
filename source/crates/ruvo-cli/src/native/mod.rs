//! アプリのソースに置かれた Swift、Java、Kotlin、C++ を、ホストに入れる形にする。
//!
//! 主な機能
//! - 変換の結果から、TS が import しているネイティブコードと補助のファイルを集める
//! - 呼び出しの受け口になるコードを言語ごとに作る
//! - 開発用に作ったホストを、中身が変わるまで `.ruvo/native` から使い回す
//! - 配布用に作ったライブラリと dex を、入力が変わるまで使い回す (reuse)
//!
//! コンパイラを動かすのは、各 OS のドライバー (platform) が受け持つ。

pub mod cpp;
pub mod dependencies;
pub mod ios_link;
pub mod jvm;
pub mod reuse;
pub mod swift;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use ruvo_compiler::{
	NativeFunction, NativeLanguage, NativeModules, NativeSource, NativeUnit, UpdateSet,
	native_files, native_headers, native_jars,
};
use sha2::{Digest, Sha256};

use crate::config::{Config, Widget};
use crate::platform::Platform;

/// 位置を使うモジュール。地図に今の位置を出す処理を入れるかを決める。
const LOCATION: &str = "ruvo/location";

/// 一つのアプリが使うネイティブコード。
pub struct NativeCode {
	root: PathBuf,
	units: Vec<NativeUnit>,
	/// アプリが使う SDK の機能のうち、Swift のライブラリに入れるもの。
	pub modules: NativeModules,
	/// 位置を使うか。
	pub location: bool,
	/// 設定で Info.plist に足す項目。開発用のアプリにも書く。
	pub ios_info_plist: serde_json::Map<String, serde_json::Value>,
	pub macos_info_plist: serde_json::Map<String, serde_json::Value>,
	/// 開発用のアプリに登録するウィジェット。配布版は `CompiledApp` から読む。
	pub widgets: Vec<Widget>,
	/// ウィジェットに出すアプリの名前。
	pub name: String,
}

/// 開発用のアプリに書く Info.plist の項目。infoPlist の指定は、説明の置き換えより優先する。
fn development_plist(
	root: &Path,
	platform: Platform,
) -> Result<serde_json::Map<String, serde_json::Value>> {
	let config = Config::load_for(root, Some(platform))?;
	let macos = platform == Platform::Macos;
	let mut values = config.info_plist;

	for (key, text) in crate::platform::permission_overrides(&config.permissions.messages, macos) {
		values.entry(key).or_insert_with(|| text.into());
	}

	Ok(values)
}

/// 開発用のアプリの作り直しに関わる SDK のモジュールか。
fn is_sdk(id: &str) -> bool {
	// 部品の名前から機能への読み替えは、配布版と同じ `mark` に任せる。
	let mut used = NativeModules::default();

	used.mark(id);
	id == LOCATION || used.any()
}

/// ネイティブコードの選び直しに関わるモジュールの id か。
pub fn is_related(id: &str) -> bool {
	is_sdk(id) || NativeLanguage::of(Path::new(id)).is_some()
}

/// 保存したときに、ネイティブコードを作り直すべきファイルか。
pub fn is_source(path: &Path) -> bool {
	NativeLanguage::of(path).is_some()
		|| path
			.extension()
			.is_some_and(|extension| extension == "h" || extension == "hpp" || extension == "jar")
}

impl NativeCode {
	/// 変換に使ったモジュールの id から、ネイティブコードだけを読む。
	pub fn load<'a>(root: &Path, ids: impl IntoIterator<Item = &'a str>) -> Result<Self> {
		let mut code = Self {
			root: root.to_owned(),
			units: Vec::new(),
			modules: NativeModules::default(),
			location: false,
			ios_info_plist: development_plist(root, Platform::Ios)?,
			macos_info_plist: development_plist(root, Platform::Macos)?,
			widgets: Vec::new(),
			name: String::new(),
		};

		for id in ids {
			code.modules.mark(id);
			code.location |= id == LOCATION;

			if NativeLanguage::of(Path::new(id)).is_none() {
				continue;
			}

			let unit = NativeUnit::load(root, id)?;

			// 機能の名前はファイル名だけで決まるので、別のフォルダーでも重ねられない。
			ensure!(
				!code.units.iter().any(|other| other.name == unit.name),
				"There are two native code files named {}. Use a different file name",
				unit.name
			);
			code.units.push(unit);
		}

		code.units.sort_by(|a, b| a.name.cmp(&b.name));
		Ok(code)
	}

	/// 配布用の変換結果から読む。
	pub fn of(root: &Path, files: &UpdateSet) -> Result<Self> {
		Self::load(root, files.modules.iter().map(|module| module.id.as_str()))
	}

	/// 指定した言語のうち、先に書いたものから順に、最初に見つかった実装。
	pub fn sources(&self, languages: &[NativeLanguage]) -> Vec<(&NativeUnit, &NativeSource)> {
		self.units
			.iter()
			.filter_map(|unit| {
				let source = languages
					.iter()
					.find_map(|language| unit.source(*language))?;

				Some((unit, source))
			})
			.collect()
	}

	/// 指定した言語のファイル。import された実装と、`src` の中の補助のファイル。
	pub fn files(&self, language: NativeLanguage) -> Vec<PathBuf> {
		let mut files = native_files(&self.root, language);

		for (_, source) in self.sources(&[language]) {
			// 実体のパスが違っても、同じファイルを二度渡さない。
			let known = files.iter().any(|path| same_file(path, &source.path));

			if !known {
				files.push(source.path.clone());
			}
		}

		files
	}

	/// プロジェクトのフォルダー。
	pub fn root(&self) -> &Path {
		&self.root
	}

	/// 一緒に組み込む jar。
	pub fn jars(&self) -> Vec<PathBuf> {
		native_jars(&self.root)
	}

	/// 作った結果を変える入力のハッシュ。
	fn fingerprint(
		&self,
		platform: &str,
		languages: &[NativeLanguage],
		artifact: &Path,
	) -> Result<String> {
		let mut hash = Sha256::new();
		// 長さを先に書いて、区切りがずれた別の入力が同じ値にならないようにする。
		let mut feed = |data: &[u8]| {
			hash.update((data.len() as u64).to_le_bytes());
			hash.update(data);
		};
		let mut files = Vec::new();

		feed(env!("CARGO_PKG_VERSION").as_bytes());
		// 成果物の場所には、エンジンのソースから求めたキーが含まれる。
		feed(artifact.as_os_str().as_encoded_bytes());
		feed(&[u8::from(self.location)]);

		feed(self.name.as_bytes());

		if platform == "ios" && !self.sources(&[NativeLanguage::Swift]).is_empty() {
			ios_link::Link::load(&self.root)?.fingerprint(&mut feed);
		}

		for widget in &self.widgets {
			feed(format!("{widget:?}").as_bytes());
		}

		for name in self.modules.names() {
			feed(name.as_bytes());
		}

		for unit in &self.units {
			feed(unit.name.as_bytes());
		}

		for language in languages {
			files.extend(self.files(*language));
		}

		if languages.contains(&NativeLanguage::Java) {
			files.extend(self.jars());
		}

		if languages.contains(&NativeLanguage::Cpp) {
			files.extend(native_headers(&self.root));
		}

		let config = self.root.join(ruvo_compiler::CONFIG_FILE);

		if config.is_file() {
			files.push(config);
		}

		for path in files {
			feed(path.as_os_str().as_encoded_bytes());
			feed(&fs::read(&path).with_context(|| format!("Cannot read {}", path.display()))?);
		}

		Ok(hash
			.finalize()
			.iter()
			.take(12)
			.map(|byte| format!("{byte:02x}"))
			.collect())
	}

	/// 開発用のホストを `.ruvo/native` に作る。中身が同じなら前の結果を使う。
	///
	/// 実行中のアプリが古いファイルを開いたままでも作れるように、毎回別のフォルダーに置く。
	pub fn cached(
		&self,
		platform: &str,
		languages: &[NativeLanguage],
		artifact: &Path,
		build: impl FnOnce(&Path) -> Result<()>,
	) -> Result<PathBuf> {
		let parent = self.root.join(".ruvo/native").join(platform);
		let target = parent.join(self.fingerprint(platform, languages, artifact)?);

		if target.is_dir() {
			return Ok(target);
		}

		eprintln!("Compiling native code for {platform}");
		fs::create_dir_all(&parent)?;
		let work = tempfile::Builder::new()
			.prefix("build-")
			.tempdir_in(&parent)?;
		let stage = work.path().join("host");

		fs::create_dir(&stage)?;
		build(&stage)?;
		fs::rename(&stage, &target)?;
		Ok(target)
	}
}

/// 使わなくなった開発用のホストを消す。使用中で消せないものは次の機会に残す。
pub fn prune(root: &Path, platform: &str, keep: &Path) {
	let Ok(entries) = fs::read_dir(root.join(".ruvo/native").join(platform)) else {
		return;
	};

	for path in entries.flatten().map(|entry| entry.path()) {
		if !keep.starts_with(&path) {
			let _ = fs::remove_dir_all(path);
		}
	}
}

/// 元のソースで `#if` の枝にあった関数の、呼び出しのコードを同じ条件で囲む。
fn guarded(function: &NativeFunction, text: String) -> String {
	match &function.condition {
		Some(condition) => format!("#if {condition}\n{text}#endif\n"),
		None => text,
	}
}

/// 実体が同じファイルか。
pub fn same_file(a: &Path, b: &Path) -> bool {
	match (a.canonicalize(), b.canonicalize()) {
		(Ok(a), Ok(b)) => a == b,
		_ => a == b,
	}
}

/// コンパイラを動かし、失敗したら、その出力をそのまま見せる。
pub fn compile(command: &mut Command, help: &str) -> Result<()> {
	let program = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {program}. {help}"))?;

	ensure!(
		result.status.success(),
		"Cannot compile native code ({program})\n{}{}",
		String::from_utf8_lossy(&result.stdout),
		String::from_utf8_lossy(&result.stderr).trim_end()
	);
	Ok(())
}
