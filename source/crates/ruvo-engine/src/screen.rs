//! SDK が送る画面の設定を読む。

use ruvo_platform::{ScreenOptions, ScreenOrientation, StatusBarContent};
use serde_json::Value;

/// すべての項目がそろった設定だけを受け付ける。形が違えば `None`。
pub(super) fn parse(value: &Value) -> Option<ScreenOptions> {
	let flag = |name: &str| value.get(name)?.as_bool();
	let text = |name: &str| value.get(name)?.as_str();

	Some(ScreenOptions {
		status_bar_hidden: flag("statusBarHidden")?,
		status_bar_content: match text("statusBarContent")? {
			"auto" => StatusBarContent::Auto,
			"light" => StatusBarContent::Light,
			"dark" => StatusBarContent::Dark,
			_ => return None,
		},
		orientation: match text("orientation")? {
			"auto" => ScreenOrientation::Auto,
			"portrait" => ScreenOrientation::Portrait,
			"landscape" => ScreenOrientation::Landscape,
			_ => return None,
		},
		keep_awake: flag("keepAwake")?,
	})
}
