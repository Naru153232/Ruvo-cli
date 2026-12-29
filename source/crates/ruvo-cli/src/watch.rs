//! プロジェクトの変更監視。短い間の連続した保存は1回にまとめる。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use notify::{EventKind, RecursiveMode, Watcher};

/// 最後のイベントからこれだけ静かになったら、まとめて1回分にする。
const QUIET: Duration = Duration::from_millis(4);
/// 書き込みが続いても、最初のイベントからこれ以上は待たない。
const MAX_WAIT: Duration = Duration::from_millis(300);
/// Compiler が読むファイル。スクリプトとスタイル、画像、フォント、音声、動画、ネイティブコードの順。
const EXTENSIONS: [&str; 34] = [
	"ts", "tsx", "js", "jsx", "mjs", "cjs", "css", "json", "png", "jpg", "jpeg", "webp", "gif",
	"svg", "ttf", "otf", "ttc", "woff", "woff2", "mp3", "m4a", "aac", "wav", "mp4", "pdf", "swift",
	"java", "kt", "jar", "cpp", "cc", "cxx", "h", "hpp",
];
const IGNORED_DIRS: [&str; 3] = ["node_modules", "target", "dist"];

/// 通知されたパスを1回分にまとめる。時刻は引数で受け取るので、OS の通知と切り離して検査できる。
struct Batch {
	pending: BTreeSet<PathBuf>,
	first: Instant,
	last: Instant,
}

impl Batch {
	/// 空の状態で作る。
	fn new(now: Instant) -> Self {
		Self {
			pending: BTreeSet::new(),
			first: now,
			last: now,
		}
	}

	/// 通知されたパスを加える。同じパスは1つにする。
	fn push(&mut self, path: PathBuf, now: Instant) {
		if self.pending.is_empty() {
			self.first = now;
		}

		self.last = now;
		self.pending.insert(path);
	}

	/// 集約中なら、まとめて返す時刻。
	fn deadline(&self) -> Option<Instant> {
		(!self.pending.is_empty()).then(|| (self.last + QUIET).min(self.first + MAX_WAIT))
	}

	/// 期限を過ぎていれば、ここまでの分を取り出す。
	fn take(&mut self, now: Instant) -> Option<Vec<PathBuf>> {
		self.deadline()
			.is_some_and(|deadline| now >= deadline)
			.then(|| std::mem::take(&mut self.pending).into_iter().collect())
	}
}

/// 監視中のプロジェクト。
pub struct Changes {
	_watcher: notify::RecommendedWatcher,
	rx: Receiver<PathBuf>,
	batch: Batch,
}

impl Changes {
	/// ディレクトリ以下の監視を始める。
	pub fn watch(root: &Path) -> Result<Self> {
		let (tx, rx) = mpsc::channel();
		let base = root.to_path_buf();
		let mut watcher =
			notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
				let Ok(event) = event else { return };

				if matches!(event.kind, EventKind::Access(_)) {
					return;
				}

				for path in event.paths {
					if is_source(&base, &path) {
						let _ = tx.send(path);
					}
				}
			})
			.context("Cannot start file watching")?;

		watcher
			.watch(root, RecursiveMode::Recursive)
			.with_context(|| format!("Cannot watch {}", root.display()))?;

		Ok(Self {
			_watcher: watcher,
			rx,
			batch: Batch::new(Instant::now()),
		})
	}

	/// 最大 `timeout` だけ待ち、まとまった変更があれば返す。
	pub fn poll(&mut self, timeout: Duration) -> Result<Option<Vec<PathBuf>>> {
		let until = Instant::now() + timeout;

		loop {
			// 次の定期確認よりも保存の集約期限が早ければ、期限に合わせて起こす。
			let deadline = self.batch.deadline().map_or(until, |due| until.min(due));
			let now = Instant::now();

			if now >= deadline && !timeout.is_zero() {
				break;
			}

			match self
				.rx
				.recv_timeout(deadline.saturating_duration_since(now))
			{
				Ok(path) => self.batch.push(path, Instant::now()),
				Err(RecvTimeoutError::Timeout) => break,
				Err(RecvTimeoutError::Disconnected) => anyhow::bail!("File watching stopped"),
			}
		}

		Ok(self.batch.take(Instant::now()))
	}
}

/// 変換に渡すべきファイルか。削除されたファイルにも使うので、中身は見ない。
fn is_source(root: &Path, path: &Path) -> bool {
	let Ok(rel) = path.strip_prefix(root) else {
		return false;
	};

	// FSEvents は監視開始時にルート自体の変更も通知する。全ファイルの再変換を避ける。
	if rel.as_os_str().is_empty() {
		return false;
	}

	// 公開設定の変更は、dev を起動し直すように知らせる。
	if rel == Path::new(".env") || rel == Path::new(".env.local") {
		return true;
	}

	let ignored = rel.components().any(|c| {
		let name = c.as_os_str().to_string_lossy();

		name.starts_with('.') || IGNORED_DIRS.contains(&name.as_ref())
	});

	if ignored {
		return false;
	}

	match path.extension().and_then(|e| e.to_str()) {
		// Compiler と同じく、大文字の拡張子も受け付ける。
		Some(ext) => EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()),
		// 拡張子がないのはディレクトリの移動や削除かもしれない。
		None => path.is_dir() || !path.exists(),
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::fs;

	/// 対象外のファイルは通知しない。
	#[test]
	fn filters_non_sources() {
		let root = Path::new("/p");

		assert!(!is_source(root, root));

		for ok in [
			"src/App.tsx",
			"src/a.css",
			"a.ts",
			"a.png",
			"a.SVG",
			"f.otf",
		] {
			assert!(is_source(root, &root.join(ok)), "{ok}");
		}

		for ng in [
			"node_modules/x/i.js",
			".git/a.ts",
			"target/a.ts",
			"src/.App.tsx.swp",
			"a.md",
			"src/App.tsx~",
		] {
			assert!(!is_source(root, &root.join(ng)), "{ng}");
		}
	}

	/// 静かになるまでの連続した保存はまとめ、その後の削除は次の1回分にする。
	#[test]
	fn batch_groups_events_until_quiet() {
		let start = Instant::now();
		let mut batch = Batch::new(start);
		let step = QUIET / 2;

		assert_eq!(batch.take(start + MAX_WAIT), None);

		batch.push("b.css".into(), start);
		batch.push("a.tsx".into(), start + step);
		batch.push("b.css".into(), start + step);
		assert_eq!(batch.take(start + step), None);
		assert_eq!(
			batch.take(start + step + QUIET),
			Some(vec!["a.tsx".into(), "b.css".into()])
		);

		batch.push("a.tsx".into(), start + MAX_WAIT);
		assert_eq!(
			batch.take(start + MAX_WAIT + QUIET),
			Some(vec!["a.tsx".into()])
		);
	}

	/// 通知が途切れなくても、最初の通知から `MAX_WAIT` で返す。
	#[test]
	fn batch_does_not_wait_forever() {
		let start = Instant::now();
		let mut batch = Batch::new(start);
		let step = QUIET / 2;
		let mut now = start;

		while now < start + MAX_WAIT {
			assert_eq!(batch.take(now), None);
			batch.push("a.tsx".into(), now);
			now += step;
		}

		assert_eq!(batch.take(now), Some(vec!["a.tsx".into()]));
	}

	/// 実際の OS の通知で、保存と削除がすべて届くことを調べる。
	///
	/// OS (macOS の FSEvents など) は通知を分けたり、前の保存を遅れて重ねて届けたりする。
	/// 何回に分かれるかは仕様にしないので、届いたパスを集めて調べる。まとめ方は上の2件で調べる。
	#[test]
	fn reports_saves_and_deletes() {
		/// 通知が途切れたとみなす時間。前の操作の通知を、次の操作の確認に使わないために待つ。
		const SETTLE: Duration = Duration::from_millis(500);
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().canonicalize().unwrap();
		let mut changes = Changes::watch(&root).unwrap();
		// `expected` がすべて届き、通知が途切れるまで集める。
		let collect = |changes: &mut Changes, expected: &[PathBuf]| {
			let start = Instant::now();
			let mut quiet = start;
			let mut seen = BTreeSet::new();

			while !expected.iter().all(|path| seen.contains(path)) || quiet.elapsed() < SETTLE {
				assert!(
					start.elapsed() < Duration::from_secs(5),
					"expected {expected:?}, got {seen:?}"
				);

				if let Some(batch) = changes.poll(Duration::from_millis(10)).unwrap() {
					seen.extend(batch);
					quiet = Instant::now();
				}
			}

			seen
		};
		let saved = [root.join("a.tsx"), root.join("b.css")];

		fs::write(&saved[0], "1").unwrap();
		fs::write(&saved[1], "2").unwrap();
		assert_eq!(
			collect(&mut changes, &saved),
			saved.iter().cloned().collect()
		);

		fs::remove_file(&saved[0]).unwrap();
		collect(&mut changes, &saved[..1]);
	}
}
