//! JavaScriptCore のリンク方法を決める。
//!
//! 主な機能
//! - Apple の OS では、OS に付属するフレームワークをリンクする
//! - `gtk` を付けた Linux では、WebKitGTK 版をリンクする。C API は同じである

/// 対象の OS と feature から、リンクするライブラリを選ぶ。
fn main() {
	println!("cargo::rerun-if-changed=build.rs");
	let vendor = std::env::var("CARGO_CFG_TARGET_VENDOR").unwrap_or_default();

	if vendor == "apple" {
		println!("cargo::rustc-link-lib=framework=JavaScriptCore");
	} else if std::env::var_os("CARGO_FEATURE_GTK").is_some() {
		println!("cargo::rustc-link-lib=javascriptcoregtk-4.1");
	}
}
