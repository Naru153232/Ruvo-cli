//! AppKit の上で Engine を動かす。
//!
//! 主な機能
//! - アプリの起動
//! - AppKit に依存する各モジュールの取りまとめ
//!
//! AppKit、Engine、JS はすべてメインスレッドで動く。例外は開発サーバーとの通信だけ。

use ruvo_platform::msg;
mod accessibility;
mod app;
#[cfg(feature = "camera")]
mod camera;
#[cfg(feature = "clipboard")]
mod clipboard;
mod control;
mod cursor;
mod dialog;
mod event;
#[cfg(feature = "mac")]
mod features;
mod host;
mod menu;
mod overlay;
#[cfg(feature = "picker")]
mod picker;
mod picture;
mod platform;
mod requests;
#[cfg(feature = "share")]
mod share;
mod startup;
mod status;
mod text_client;
#[cfg(feature = "mac")]
mod toolbar;
mod view;
mod viewport;
mod window;

use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use ruvo_render_apple as surface;

/// OS の画面に出す文言を日本語にするかを返す。ほかの言語の利用者には英語で出す。
fn prefers_japanese() -> bool {
	objc2_foundation::NSLocale::preferredLanguages()
		.firstObject()
		.is_some_and(|language| language.to_string().starts_with("ja"))
}

/// AppKit のアプリを起動する。
pub fn run() {
	abort_on_panic();
	ruvo_platform::message::set_language(if prefers_japanese() { "ja" } else { "en" });
	let Some(mtm) = MainThreadMarker::new() else {
		eprintln!("{}", msg!("thread.main_only"));
		return;
	};
	let app = NSApplication::sharedApplication(mtm);

	// 実行ファイルを直接起動した場合にも、Dock とメニューを使うことを明示する。
	app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
	// NSApplication は代理を保持しないので、run が終わるまでここで所有する。
	let delegate = app::AppDelegate::new(mtm);

	app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
	app.run();
}

/// panic したら、内容を表示して終了させる。
///
/// AppKit から呼ばれる関数の外へ巻き戻しが伝わると動作が保証されないため、
/// 巻き戻しが始まる前に止める。
fn abort_on_panic() {
	let report = std::panic::take_hook();

	std::panic::set_hook(Box::new(move |info| {
		report(info);
		std::process::abort();
	}));
}
