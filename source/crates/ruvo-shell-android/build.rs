//! 共有ライブラリを、16 KB ページの端末でも読み込める整列にする。
//!
//! NDK r28 以降では既定だが、それより前の NDK でも同じ結果になるよう明示する。

/// Android 向けのときだけ、リンカーに整列の単位を渡す。
fn main() {
	println!("cargo::rerun-if-changed=build.rs");

	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
		println!("cargo::rustc-link-arg-cdylib=-Wl,-z,max-page-size=16384");
	}
}
