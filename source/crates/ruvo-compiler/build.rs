//! 変換結果の保存に使う版の識別子を、コンパイラのソースと依存の固定内容から作る。
//! パッケージの版が同じまま実装だけが変わっても、古い保存結果を使わないようにする。

use std::fs;
use std::path::{Path, PathBuf};

/// 64 ビットの FNV-1a。ビルドのたびに同じ値になる。
fn mix(hash: &mut u64, bytes: &[u8]) {
	for byte in bytes {
		*hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
	}
}

/// ディレクトリ内のファイルを名前の順に集める。
fn files(dir: &Path, found: &mut Vec<PathBuf>) {
	let Ok(entries) = fs::read_dir(dir) else {
		return;
	};

	for entry in entries.flatten() {
		let path = entry.path();

		if path.is_dir() {
			files(&path, found);
		} else {
			found.push(path);
		}
	}
}

/// ソース、Cargo.toml、ワークスペースの Cargo.lock の内容を識別子にまとめる。
fn main() {
	let mut inputs = Vec::new();

	files(Path::new("src"), &mut inputs);
	inputs.push(PathBuf::from("Cargo.toml"));
	inputs.push(PathBuf::from("../../Cargo.lock"));
	// SDK の公開名を変えると、同じアプリの import の振り分けも変わる。
	let sdk = Path::new("../../packages/ruvo/src");

	for path in [
		"index.ts",
		"core/core.ts",
		"device/device.ts",
		"compat/react-native.ts",
	] {
		inputs.push(sdk.join(path));
	}

	inputs.sort();

	let mut hash = 0xcbf2_9ce4_8422_2325_u64;

	for path in &inputs {
		println!("cargo:rerun-if-changed={}", path.display());
		// 単体で配布した場合など、ファイルがなければ名前だけを含める。
		mix(&mut hash, path.to_string_lossy().as_bytes());
		mix(&mut hash, &fs::read(path).unwrap_or_default());
	}

	println!("cargo:rerun-if-changed=src");
	println!("cargo:rerun-if-changed=build.rs");
	let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();

	println!("cargo:rustc-env=RUVO_COMPILER_FINGERPRINT={version}-{hash:016x}");
}
