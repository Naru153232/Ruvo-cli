//! UIKit の上で Engine を動かす。
//!
//! 主な機能
//! - アプリの起動
//! - UIKit に依存する各モジュールの取りまとめ
//!
//! UIKit、Engine、JS はすべてメインスレッドで動く。例外は、開発サーバーとの通信と画像の展開だけ。

use ruvo_platform::msg;
mod accessibility;
mod app;
mod back;
#[cfg(feature = "camera")]
mod camera;
#[cfg(feature = "clipboard")]
mod clipboard;
mod color_dialog;
mod context_menu;
mod control;
mod controller;
mod dialog;
mod handle;
mod host;
mod indirect;
mod input_traits;
mod keyboard;
mod moving;
mod overlay;
#[cfg(feature = "picker")]
mod picker;
mod picture;
mod platform;
mod requests;
mod screen;
mod selection;
#[cfg(feature = "share")]
mod share;
mod sheet;
mod startup;
mod text_query;
mod text_types;
mod text_view;
mod touch;
mod transition;
mod undo;
mod viewport;

use objc2::{ClassType, MainThreadMarker};
use objc2_foundation::NSString;
use objc2_ui_kit::UIApplication;
use ruvo_render_apple as surface;

/// UIKit のアプリを起動する。
pub fn run() {
	abort_on_panic();
	let Some(mtm) = MainThreadMarker::new() else {
		eprintln!("{}", msg!("thread.main_only"));
		return;
	};
	let delegate = NSString::from_class(app::AppDelegate::class());

	UIApplication::main(None, Some(&delegate), mtm);
}

/// panic したら、内容を表示して終了させる。
///
/// UIKit から呼ばれる関数の外へ巻き戻しが伝わると動作が保証されないため、
/// 巻き戻しが始まる前に止める。
fn abort_on_panic() {
	let report = std::panic::take_hook();

	std::panic::set_hook(Box::new(move |info| {
		report(info);
		std::process::abort();
	}));
}
