//! Windows と Linux のホストが共有する処理。OS の API は呼ばない。
//!
//! 主な機能
//! - Engine と、QuickJS、文字の配置、CPU 描画の組み立て
//! - Engine の依頼の保管と、画像の受け渡し
//! - 開発サーバーから届いた内容の、画面のスレッドへの受け渡し
//! - アプリの C++ のコードと、バックグラウンド処理の呼び出し
//! - 押されているキーとボタンの管理、編集のショートカット
//!
//! OS ごとの差は [`Os`] として受け取る。ウィンドウ、画素の表示、IME、読み上げは各ホストが持つ。

#[cfg(feature = "accessibility")]
pub mod accessibility;
#[cfg(feature = "native")]
mod background;
mod bundle;
#[cfg(feature = "development")]
mod connection;
pub mod editing;
mod host;
pub mod keyboard;
#[cfg(feature = "media")]
mod media;
pub mod mouse;
#[cfg(feature = "native")]
mod native;
#[cfg(feature = "network")]
mod network;
#[cfg(feature = "notifications")]
mod notifications;
#[cfg(feature = "photos")]
mod photos;
#[cfg(feature = "picker")]
mod picker;
mod picture;
mod platform;
#[cfg(feature = "native")]
mod system;

#[cfg(feature = "native")]
pub use background::Conditions;
pub use bundle::Bundle;
#[cfg(feature = "development")]
pub use connection::Connection;
pub use host::{DesktopEngine, Drawn, Host};
#[cfg(feature = "media")]
pub use media::Players;
#[cfg(feature = "video")]
pub use media::fit_video;
#[cfg(feature = "native")]
pub use native::{ViewHandle, set_wake};
pub use picture::{MAX_SIDE, Picture, fit, fit_within};
pub use platform::{DesktopPlatform, DialogOp, Os, Requests};
#[cfg(feature = "development")]
pub use ruvo_dev_client::LinkEvent;
pub use ruvo_render_cpu::Decoder;
