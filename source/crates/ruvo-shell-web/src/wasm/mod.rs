//! WebAssembly としてだけビルドする、ブラウザとのつなぎ目。

mod app;
mod elements;
mod exports;
mod ffi;
mod fonts;
mod js;
#[cfg(any(feature = "media", not(feature = "packaged")))]
mod media;
mod platform;
mod renderer;
