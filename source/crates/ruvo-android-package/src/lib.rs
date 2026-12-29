//! Android のホストを APK にまとめる。`ruvo dev android` から呼ばれる。
//!
//! 主な機能
//! - Android SDK、NDK、JDK の検出
//! - cargo が Android 向けにビルドするための環境変数の用意
//! - Java のコンパイル、APK の作成、整列、署名
//! - アプリの Java と Kotlin のコンパイルと、APK への追加
//! - 16 KB ページの端末で動くことの検査
//!
//! Gradle は使わない。必要なのは SDK の build-tools と platforms、NDK、JDK だけである。

mod abi;
mod apk;
mod bundle;
mod code;
mod elf;
mod error;
mod keystore;
mod sdk;
mod tool;
mod version;
mod widget_classes;
mod widgets;

pub use abi::Abi;
pub use apk::{ApkInputs, AppFeatures, NativeLibrary, PackagedApp};
pub use bundle::BundleSigning;
pub use code::AppCode;
pub use error::PackageError;
pub use sdk::AndroidSdk;
pub use widget_classes::add_dex;
pub use widgets::{Widget, WidgetSize, widget_receivers, widget_resources};

/// アプリの識別子。
pub const APPLICATION_ID: &str = "dev.ruvo.shell";

/// `am start -n` に渡す起動先。
pub const ACTIVITY: &str = "dev.ruvo.shell/.MainActivity";

/// ホストの Cargo パッケージ名。
pub const SHELL_PACKAGE: &str = "ruvo-shell-android";

/// cargo が作る共有ライブラリのファイル名。
pub const LIBRARY_FILE: &str = "libruvo_shell_android.so";

/// アプリ専用領域から見た、開発サーバーの接続設定の場所。
pub const DEV_CONFIG_PATH: &str = "files/ruvo-dev.json";

/// 動作する最も古い Android の API レベル。
pub const MIN_SDK: u32 = 26;

/// 共有ライブラリの整列の単位。Android 15 以降には 16 KB ページの端末がある。
pub const PAGE_SIZE: u64 = 16 * 1024;
