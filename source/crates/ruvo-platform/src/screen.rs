//! アプリが選べる、OS の画面の扱い。

/// ホストが変えられる項目。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScreenSupport {
	/// ステータスバーの表示と、その文字の色。
	pub status_bar: bool,
	pub orientation: bool,
	pub keep_awake: bool,
}

/// 画面の設定。既定値は、どれも OS に任せる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScreenOptions {
	pub status_bar_hidden: bool,
	pub status_bar_content: StatusBarContent,
	pub orientation: ScreenOrientation,
	/// 操作がなくても画面を消さないか。
	pub keep_awake: bool,
}

/// ステータスバーの文字の色。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatusBarContent {
	/// OS の配色に合わせる。
	#[default]
	Auto,
	/// 明るい文字。暗い背景に使う。
	Light,
	/// 暗い文字。明るい背景に使う。
	Dark,
}

/// 画面の向き。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScreenOrientation {
	/// 端末の向きと OS の設定に従う。
	#[default]
	Auto,
	Portrait,
	Landscape,
}
