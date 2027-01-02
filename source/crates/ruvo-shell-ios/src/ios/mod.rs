//! UIKit の上で Engine を動かす。
//!
//! 主な機能
//! - アプリの起動
//! - UIKit に依存する各モジュールの取りまとめ
//!
//! UIKit、Engine、JS はすべてメインスレッドで動く。例外は、開発サーバーとの通信と画像の展開だけ。

// 起動するコードと保存先を、同じ版の組み合わせから選ぶ。
#[cfg(feature = "development")]
use ruvo_host_apple::development as build_mode;
#[cfg(not(feature = "development"))]
use ruvo_host_apple::packaged as build_mode;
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
mod menu;
mod moving;
mod overlay;
#[cfg(feature = "picker")]
mod picker;
mod picture;
mod platform;
mod popover;
mod present;
mod requests;
#[cfg(feature = "development")]
mod resume;
mod screen;
mod selection;
#[cfg(feature = "share")]
mod share;
mod sheet;
mod startup;
mod text_query;
mod text_types;
mod text_view;
#[cfg_attr(not(feature = "development"), path = "timing_off.rs")]
mod timing;
mod touch;
mod trace;
mod transition;
mod undo;
mod viewport;
#[cfg(feature = "development")]
mod welcome;

use objc2::{ClassType, MainThreadMarker};
use objc2_foundation::NSString;
use objc2_ui_kit::UIApplication;
use ruvo_render_apple as surface;

/// UIKit のアプリを起動する。
pub fn run() {
	startup::launch_mark("main");
	// 保存先を読む前、ほかのスレッドを作る前に呼ぶ。
	#[cfg(feature = "development")]
	resume::restore();
	let Some(mtm) = MainThreadMarker::new() else {
		eprintln!("{}", msg!("thread.main_only"));
		return;
	};
	let delegate = NSString::from_class(app::AppDelegate::class());

	UIApplication::main(None, Some(&delegate), mtm);
}
