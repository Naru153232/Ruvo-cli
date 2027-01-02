//! iOS と macOS の OS 固有の機能と、アプリの Swift のコードを、TS から使えるようにする受け渡し。
//!
//! 主な機能
//! - CLI がアプリに入れた Swift のライブラリ (libRuvoNative.dylib) を実行中に開く
//! - [`ruvo_platform::NativeCall`] を Swift に渡し、結果をメインスレッドで返す
//! - センサーや購入の更新など、続けて届く値を Engine に渡す
//! - 起動時のバックグラウンド処理の登録と、プッシュ通知の端末トークンの受け渡し
//!
//! 連絡先、カレンダー、写真、ActivityKit、StoreKit 2 などは Swift からしか使いやすく
//! 呼べないため、各機能は swift フォルダーにあり、アプリが使うものだけを CLI が変換する。

/// SDK とホストが知っている機能の名前。Swift の各ファイルの `name` と合わせる。
pub const MODULES: [&str; 19] = [
	"contacts",
	"calendar",
	"photos",
	"motion",
	"liveActivities",
	"purchases",
	"review",
	"system",
	"background",
	"push",
	// 画面に重ねる部品だけを持つ。手続きはない。
	"tabBar",
	"toolbar",
	"symbol",
	// 画面に重ねる部品と、その操作や中身の受け渡しを持つ。
	"webView",
	"pdf",
	"appleSignIn",
	"map",
	"quickLook",
	"widgetActions",
];

/// アプリのソースに書かれた Swift の機能の名前の始まり。CLI が付ける。
pub const APP_PREFIX: &str = "app_";

#[cfg(target_vendor = "apple")]
mod bridge;

#[cfg(target_vendor = "apple")]
pub use bridge::*;
