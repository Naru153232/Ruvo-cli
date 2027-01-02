//! Ruvoの共通Engine。UIツリー、CSS、配置、入力、動きを持ち、描画命令を作る。
//!
//! OS、JSエンジン、描画方法には依存しない。ホストは [`Engine::new`] に自分の実装を渡し、
//! 更新を [`Engine::apply_update`]、OSのイベントを [`Engine::handle`] に渡す。描画を頼まれたら
//! [`Engine::frame`] が返す画面を描く。

mod assets;
mod autoscroll;
mod camera;
mod canvas;
mod commands;
mod containing;
pub mod css;
mod device;
mod dialog;
mod edit;
mod engine;
mod fonts;
mod hints;
mod history;
mod hit;
mod input;
mod layout;
mod lines;
mod location;
mod log;
mod measure;
mod media;
mod menu;
mod modal;
mod motion;
mod notifications;
mod overflow;
mod paint;
mod pseudo;
mod remote_image;
mod restyle;
mod screen;
mod script;
mod scroll;
mod selection;
mod semantics;
mod service;
mod sort;
mod sourcemap;
mod space;
mod sticky;
mod storage;
mod svg;
mod text;
mod text_input;
mod text_transform;
mod touch;
mod touch_edit;
mod tree;
mod vector;
mod widgets;
mod window;

pub use edit::{EditCommand, Motion, TextInputState};
pub use engine::{Engine, read_resources};
pub use input::{ContextMenu, watch_control_drag};
pub use scroll::NativePage;
pub use selection::SelectionEnd;
pub use semantics::encode_semantics;
