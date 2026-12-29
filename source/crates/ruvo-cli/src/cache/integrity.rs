//! 保存前と再利用時にパス・種類・内容を照合して、破損したキャッシュの起動を防ぐ。
//! 同じユーザーがマニフェストまで書き換えられる状況に対する署名ではない。

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

/// マニフェストはキャッシュ直下の単一の名前だけを参照できる。
pub(super) fn child(root: &Path, name: &str) -> Option<PathBuf> {
	let mut components = Path::new(name).components();

	match (components.next(), components.next()) {
		(Some(Component::Normal(part)), None) if part == name => Some(root.join(part)),
		_ => None,
	}
}

/// ディレクトリの場合も、読み込み順によらない一意の記録を作る。
pub(crate) fn fingerprint(path: &Path) -> Result<(u64, String)> {
	let mut hash = Sha256::new();
	let size = visit(&mut hash, path)?;

	Ok((size, format!("{:x}", hash.finalize())))
}

/// ファイル本体はストリームとして読み、大きなバイナリを一括確保しない。
fn visit(hash: &mut Sha256, path: &Path) -> Result<u64> {
	let info = path.symlink_metadata()?;

	if info.is_file() {
		hash.update(b"F");
		hash.update(info.len().to_le_bytes());
		let bytes = io::copy(&mut fs::File::open(path)?, hash)?;

		ensure!(bytes == info.len(), "The size changed while reading");
		return Ok(bytes);
	}

	ensure!(info.is_dir(), "Links and special files cannot be cached");
	let mut files = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;

	files.sort_by_key(|file| file.file_name());
	hash.update(b"D");
	hash.update((files.len() as u64).to_le_bytes());
	let mut size = 0;

	for file in files {
		let name = file.file_name();
		let name = name.to_str().context("File name is not valid UTF-8")?;

		hash.update((name.len() as u64).to_le_bytes());
		hash.update(name.as_bytes());
		size += visit(hash, &file.path())?;
	}

	Ok(size)
}
