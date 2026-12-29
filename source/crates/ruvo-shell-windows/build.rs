//! Windows 用の実行ファイルに、リンカーへの指定を足す。
//!
//! メインスレッドは既定で 1 MiB しかないので、JavaScript の上限(4 MiB)より広くする。
//! MSVC では、今の見た目のコモン コントロールを読むマニフェストも埋め込む。

/// コモン コントロールの第 6 版を使う宣言。これがないと、古い版が読まれる。
const CONTROLS: &str = "type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' \
	processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'";

fn main() {
	println!("cargo::rerun-if-changed=build.rs");

	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
		return;
	}

	if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
		println!("cargo::rustc-link-arg-bins=-Wl,--stack,8388608");
		return;
	}

	println!("cargo::rustc-link-arg-bins=/STACK:8388608");
	println!("cargo::rustc-link-arg-bins=/MANIFEST:EMBED");
	println!("cargo::rustc-link-arg-bins=/MANIFESTDEPENDENCY:{CONTROLS}");
}
