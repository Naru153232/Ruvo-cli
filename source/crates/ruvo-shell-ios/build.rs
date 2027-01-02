//! iOS シミュレーター用の実行ファイルに、キーチェーンを使うための権限を埋め込む。
//!
//! シミュレーターでは、署名に権限を付けるとアプリが起動できないため、Xcode と同じく
//! `__TEXT,__entitlements` に入れる。実機向けは配布用の署名が権限を持つので、何もしない。

use std::env;
use std::fs;
use std::path::PathBuf;

/// 開発用アプリの識別子。Info.plist の値と同じ。
const DEVELOPMENT_IDENTIFIER: &str = "dev.ruvo.shell";

/// シミュレーター向けのときだけ、リンカーに埋め込むファイルを渡す。
fn main() {
	println!("cargo:rerun-if-changed=build.rs");
	// 最低 OS を変更したら共有のビルド先でも実行ファイルを再リンクする。
	println!("cargo:rerun-if-env-changed=IPHONEOS_DEPLOYMENT_TARGET");

	let value = |name: &str| env::var(name).unwrap_or_default();
	let simulator = value("CARGO_CFG_TARGET_OS") == "ios"
		&& (value("CARGO_CFG_TARGET_ABI") == "sim" || value("CARGO_CFG_TARGET_ARCH") == "x86_64");

	if !simulator {
		return;
	}

	let path = PathBuf::from(value("OUT_DIR")).join("simulator.entitlements");
	let plist = ruvo_protocol::simulator_entitlements(DEVELOPMENT_IDENTIFIER)
		.expect("The development identifier is too long");

	fs::write(&path, plist).expect("Cannot write the simulator entitlements");
	println!(
		"cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__entitlements,{}",
		path.display()
	);
}
