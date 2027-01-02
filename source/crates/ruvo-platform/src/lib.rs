//! 共通Engineと各プラットフォームの境界を定義する。
//!
//! ホスト(ruvo-shell-*)はウィンドウ、描画面、通信、イベントループを持ち、Engineを呼び出す。
//!
//! 1. ホストは [`Platform`]、[`TextSystem`]、[`JsEngine`] を実装してEngineに渡す。
//! 2. OSの入力を [`Event`] に直してEngineに渡す。
//! 3. Engineが [`Platform::request_frame`] を呼んだら、次の画面更新でEngineから
//!    [`Scene`] を受け取り、[`Renderer`] で描く。要求がなければ何も描かない。
//!
//! Engineは描画面を持たない。描画面を失ったホストは、作り直してから同じ [`Scene`] を描けばよい。
//! ここにはOS、JSエンジン、スレッド、時計に依存するものを置かない。どのtraitもSendを求めない。

mod asset;
mod camera;
mod control;
mod decoration;
mod device;
mod dialog;
mod event;
mod exclusion;
mod files;
mod filter;
mod font_face;
mod geometry;
mod hints;
mod host;
mod js;
mod location;
mod media;
mod memory;
mod menu;
mod notifications;
mod overlay;
mod projection;
mod queued;
mod scene;
mod screen;
mod semantics;
mod service;
mod storage;
mod text;
mod text_shadow;
mod window;

pub use ruvo_protocol::{message, msg};

pub use asset::AssetBytes;
pub use camera::*;
pub use control::*;
pub use decoration::*;
pub use device::*;
pub use dialog::*;
pub use event::*;
pub use exclusion::*;
pub use files::*;
pub use filter::Filter;
pub use font_face::*;
pub use geometry::*;
pub use hints::*;
pub use host::*;
pub use js::*;
pub use location::*;
pub use media::*;
pub use memory::*;
pub use menu::*;
pub use notifications::*;
pub use overlay::*;
pub use projection::*;
pub use scene::*;
pub use screen::*;
pub use semantics::*;
pub use service::*;
pub use storage::*;
pub use text::*;
pub use text_shadow::*;
pub use window::*;
