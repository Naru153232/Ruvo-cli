//! iOS と macOS のウィジェットへの受け渡し。
//!
//! 主な機能
//! - 表示データを、拡張機能も読める場所に保存する
//! - WidgetKit に描き直しを頼む
//!
//! WidgetKit は Swift からしか呼べない。CLI がアプリに入れた小さなライブラリを、実行中に開く。
//! 表示する側は swift フォルダーにあり、保存先と名前の決まりを合わせる。

#[cfg(target_vendor = "apple")]
mod platform;
#[cfg(target_vendor = "apple")]
mod store;

#[cfg(target_vendor = "apple")]
pub use store::Widgets;
