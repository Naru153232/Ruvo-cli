//! デスクトップのウィンドウの扱い。

use crate::Size;

/// ウィンドウの設定。既定値は、どれも OS と利用者に任せる。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowOptions {
	/// 題名。`None` ならアプリの名前にする。
	pub title: Option<String>,
	/// 中身の大きさ（論理ピクセル）。変わったときだけ反映し、利用者が後で変えた大きさは戻さない。
	pub size: Option<Size>,
	pub fullscreen: bool,
}
