//! iOS と macOS の、前面での一回だけの概算の位置取得。
//!
//! 主な機能
//! - 許可の照会と、押下時の許可の申請
//! - 一回だけの測位と中止
//!
//! すべてメインスレッドで動く。座標は [`ruvo_platform::LocationFix`] に丸めてから渡し、
//! ここには残さない。ログや OS のエラー文にも位置に関わる値を出さない。

pub mod flow;
mod platform;

#[cfg(target_vendor = "apple")]
mod service;

#[cfg(target_vendor = "apple")]
pub use service::{available, cancel, permission, start};
