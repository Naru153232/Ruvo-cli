//! 保存先の容量を上限以下に保つ。対象は保存ファイルと、中断で残った一時ファイルだけ。

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// 書き込み中のファイル名の先頭。
pub(super) const TEMPORARY: &str = ".tmp-";

/// 書き込みが中断したとみなすまでの時間。
const ABANDONED: Duration = Duration::from_secs(600);

/// 古い一時ファイルを消し、合計が `limit` を超える分を更新の古い順に消す。
/// リンクやディレクトリには触れない。失敗は無視し、次の全変換でやり直す。
pub(super) fn run(dir: &Path, limit: u64) {
	let Ok(entries) = fs::read_dir(dir) else {
		return;
	};

	let now = SystemTime::now();
	let mut files = Vec::new();
	let mut total = 0_u64;

	for entry in entries.flatten() {
		let path = entry.path();

		let Ok(meta) = path.symlink_metadata() else {
			continue;
		};

		if !meta.is_file() {
			continue;
		}

		let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

		if entry.file_name().to_string_lossy().starts_with(TEMPORARY) {
			if now
				.duration_since(modified)
				.is_ok_and(|age| age > ABANDONED)
			{
				let _ = fs::remove_file(&path);
			}
		} else if super::is_entry(&path) {
			total += meta.len();
			files.push((modified, path, meta.len()));
		}
	}

	if total <= limit {
		return;
	}

	// 同じ時刻なら名前の順にして、結果を毎回同じにする。
	files.sort();

	for (_, path, size) in files {
		if total <= limit {
			break;
		}

		if fs::remove_file(&path).is_ok() {
			total -= size;
		}
	}
}
