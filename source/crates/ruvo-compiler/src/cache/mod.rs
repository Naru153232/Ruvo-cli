//! 変換結果をディスクに保存し、次の起動で同じ入力の変換を省く。
//!
//! 1 モジュールにつき 1 ファイルを置き、変更のたびに同じファイルを置き換える。
//! 入力、設定、コンパイラの版が保存時と違うか、内容が壊れていれば使わずに変換し直す。
//! 保存先の読み書きに失敗しても変換は続ける。

mod format;
mod prune;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::script::Script;
use format::Input;

/// このビルドのコンパイラを表す識別子。build.rs がソースと依存の固定内容から作る。
pub(crate) const VERSION: &str = env!("RUVO_COMPILER_FINGERPRINT");

/// 保存先の容量の既定の上限。
pub const DEFAULT_CACHE_LIMIT: u64 = 256 * 1024 * 1024;

/// これより大きいファイルは読まずに変換し直す。
const MAX_ENTRY: u64 = 64 * 1024 * 1024;

/// 保存ファイルの拡張子。
const EXTENSION: &str = "vxc";

/// 保存した変換結果の利用状況。開発ツールの計測に使う。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
	/// 保存した結果を使った回数。
	pub hits: u64,
	/// 保存した結果がなく、変換した回数。
	pub misses: u64,
	/// 保存ファイルはあったが、入力や版の違い、破損のため使わなかった回数。
	pub rejected: u64,
	/// 変換結果を保存した回数。
	pub stored: u64,
}

/// 一時ファイルの名前を分ける連番。同じプロセスの複数のコンパイラが同じ保存先を使っても重ならない。
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 複数のスレッドから数える利用状況。
#[derive(Default)]
struct Counters {
	hits: AtomicU64,
	misses: AtomicU64,
	rejected: AtomicU64,
	stored: AtomicU64,
}

/// 1 つのプロジェクトの保存先。
pub(crate) struct Store {
	dir: PathBuf,
	version: String,
	limit: u64,
	counters: Counters,
}

impl Store {
	/// `dir` を保存先にする。ディレクトリは最初の保存時に作る。
	pub fn new(dir: PathBuf, version: &str, limit: u64) -> Self {
		Store {
			dir,
			version: version.to_string(),
			limit,
			counters: Counters::default(),
		}
	}

	/// id ごとのファイル。id が違って名前が重なった場合は、内容の照合で外れて置き換わる。
	fn path(&self, id: &str) -> PathBuf {
		let name = format::checksum(id.as_bytes());

		self.dir.join(format!("{name:016x}.{EXTENSION}"))
	}

	/// 照合に使う入力をまとめる。
	fn input<'a>(&'a self, id: &'a str, entry: bool, source: &'a str) -> Input<'a> {
		Input {
			version: &self.version,
			id,
			entry,
			source,
		}
	}

	/// 同じ入力の変換結果があれば返す。import の解決先は呼び出し側が確認する。
	pub fn load(&self, id: &str, entry: bool, source: &str) -> Option<Script> {
		let path = self.path(id);
		let readable = fs::metadata(&path).is_ok_and(|meta| meta.len() <= MAX_ENTRY);

		let Some(bytes) = readable.then(|| fs::read(&path).ok()).flatten() else {
			self.counters.misses.fetch_add(1, Ordering::Relaxed);
			return None;
		};

		let script = format::decode(&bytes, &self.input(id, entry, source));
		let counter = if script.is_some() {
			&self.counters.hits
		} else {
			&self.counters.rejected
		};

		counter.fetch_add(1, Ordering::Relaxed);
		script
	}

	/// 保存した結果の import の解決先が現在と違っていた。利用の数から外す。
	pub fn reject(&self) {
		self.counters.hits.fetch_sub(1, Ordering::Relaxed);
		self.counters.rejected.fetch_add(1, Ordering::Relaxed);
	}

	/// 変換結果を保存する。別名で書いてから置き換え、書きかけのファイルを読ませない。
	pub fn save(&self, id: &str, entry: bool, source: &str, script: &Script) {
		let bytes = format::encode(&self.input(id, entry, source), script);

		if bytes.len() as u64 > MAX_ENTRY || fs::create_dir_all(&self.dir).is_err() {
			return;
		}

		let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
		let temporary = self.dir.join(format!(
			"{}{}-{sequence}",
			prune::TEMPORARY,
			std::process::id()
		));

		if fs::write(&temporary, bytes).is_ok() && fs::rename(&temporary, self.path(id)).is_ok() {
			self.counters.stored.fetch_add(1, Ordering::Relaxed);
		} else {
			let _ = fs::remove_file(&temporary);
		}
	}

	/// 上限を超えた分を古い順に消す。全変換の後に呼ぶ。
	pub fn prune(&self) {
		prune::run(&self.dir, self.limit);
	}

	/// これまでの利用状況。
	pub fn stats(&self) -> CacheStats {
		let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);

		CacheStats {
			hits: read(&self.counters.hits),
			misses: read(&self.counters.misses),
			rejected: read(&self.counters.rejected),
			stored: read(&self.counters.stored),
		}
	}
}

/// 保存ファイルかどうか。整理の対象を、この形式の名前に限る。
fn is_entry(path: &Path) -> bool {
	path.extension().is_some_and(|ext| ext == EXTENSION)
}

/// 記録した import の解決先が、現在のファイル構成でも同じか。
/// ファイルの追加や削除で、内容が同じでも解決先が変わることがある。
fn resolves_same(sources: &crate::barrel::Sources, id: &str, script: &Script) -> bool {
	script
		.imports
		.iter()
		.all(|import| sources.same_target(id, import))
		&& script.unsplit.iter().all(|group| group.unchanged(sources))
}

impl crate::Compiler {
	/// 変換結果を `dir` に保存し、次の起動から同じ入力の変換を省く。
	/// プロジェクトごとに別のディレクトリを指定する。消しても次の変換で作り直す。
	pub fn with_cache(self, dir: impl Into<PathBuf>) -> Self {
		self.with_cache_options(dir, VERSION, DEFAULT_CACHE_LIMIT)
	}

	/// 保存先の容量の上限をバイト数で指定する。全変換のたびに古い順に消す。
	pub fn with_cache_limit(self, dir: impl Into<PathBuf>, limit: u64) -> Self {
		self.with_cache_options(dir, VERSION, limit)
	}

	/// コンパイラの版を指定して保存先を設定する。
	pub(crate) fn with_cache_options(
		mut self,
		dir: impl Into<PathBuf>,
		version: &str,
		limit: u64,
	) -> Self {
		self.cache = Some(Store::new(dir.into(), version, limit));
		self
	}

	/// 保存した変換結果の利用状況。保存先を指定していなければすべて 0。
	pub fn cache_stats(&self) -> CacheStats {
		self.cache.as_ref().map(Store::stats).unwrap_or_default()
	}

	/// id のスクリプトを、変換済みの結果、保存先、新しい変換の順に用意する。
	pub(crate) fn prepare_script(
		&mut self,
		sources: &crate::barrel::Sources,
		id: &str,
	) -> Result<(), Vec<crate::Diagnostic>> {
		if (self.scripts.get(id)).is_some_and(|script| resolves_same(sources, id, script)) {
			return Ok(());
		}

		self.scripts.remove(id);

		let script = load_script(
			sources,
			&self.entry,
			self.cache.as_ref(),
			&self.public_env,
			id,
		)?;

		self.scripts.insert(id.to_string(), script);
		Ok(())
	}
}

/// ファイルを読み、保存した結果が使えればそれを、使えなければ変換した結果を返す。
/// 並列で同じ素材を調べるときは、今回の変換に限って公開名の解析結果を共有する。
pub(crate) fn load_script(
	sources: &crate::barrel::Sources,
	entry: &str,
	cache: Option<&Store>,
	env: &crate::PublicEnv,
	id: &str,
) -> Result<Script, Vec<crate::Diagnostic>> {
	let root = sources.root.as_path();

	// ネイティブコードは宣言を読むだけで済むため保存しない。
	if crate::native_code::is_native(id) {
		return crate::native_code::compile(root, id);
	}

	let entry = id == entry;
	let source = match crate::barrel::part(sources, id) {
		Some(text) => text,
		None => crate::read(root, id).map_err(|error| vec![error])?,
	};
	// JSON は検査だけで変換が済むため保存しない。
	let store = cache.filter(|_| !crate::json::is_json(id));
	let saved = store.and_then(|store| {
		let script = store.load(id, entry, &source)?;

		if resolves_same(sources, id, &script) {
			return Some(script);
		}

		store.reject();
		None
	});

	if let Some(script) = saved {
		return Ok(script);
	}

	let script = crate::script::compile_as(sources, id, &source, entry, env)?;

	// 公開値を埋め込んだ結果は保存しない。値を変えた後に古い値が残らないようにする。
	if let Some(store) = store.filter(|_| !script.uses_public_env) {
		store.save(id, entry, &source, &script);
	}

	Ok(script)
}
