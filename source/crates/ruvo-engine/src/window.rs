//! SDK が送るウィンドウの設定を読む。

use ruvo_platform::{Size, WindowOptions};
use serde_json::Value;

/// 題名の長さと、一辺の大きさの上限。
const MAX_TITLE: usize = 256;
const MAX_SIDE: f64 = 16384.0;

/// すべての項目がそろった設定だけを受け付ける。形が違えば `None`。
pub(super) fn parse(value: &Value) -> Option<WindowOptions> {
	let title = match value.get("title")? {
		Value::Null => None,
		Value::String(title) if is_title(title) => Some(title.clone()),
		_ => return None,
	};
	let size = match (value.get("width")?, value.get("height")?) {
		(Value::Null, Value::Null) => None,
		(width, height) => Some(Size {
			width: side(width)?,
			height: side(height)?,
		}),
	};

	Some(WindowOptions {
		title,
		size,
		fullscreen: value.get("fullscreen")?.as_bool()?,
	})
}

/// 一行で表示できる長さの題名かを返す。
pub(super) fn is_title(title: &str) -> bool {
	!title.is_empty() && title.len() <= MAX_TITLE && !title.contains(char::is_control)
}

/// 一辺の大きさを読む。範囲の外なら `None`。
fn side(value: &Value) -> Option<f32> {
	let side = value.as_f64()?;

	(1.0..=MAX_SIDE).contains(&side).then_some(side as f32)
}
