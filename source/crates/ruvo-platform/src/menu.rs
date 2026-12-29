//! デスクトップのメニューバーに、アプリが加えるメニュー。

/// メニュー1つ分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
	pub title: String,
	/// 「編集」メニューより前に置くか。ファイルを扱うメニューなどに使う。
	pub before_edit: bool,
	/// 並べる項目。`None` は区切り線。
	pub items: Vec<Option<MenuItem>>,
}

/// 選べる項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
	/// 選んだことを Engine に伝えるときの番号。
	pub id: u32,
	pub title: String,
	pub shortcut: Option<Shortcut>,
	pub disabled: bool,
	pub checked: bool,
}

/// 項目を選ぶキー。macOS は Command、ほかは Ctrl と一緒に押す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
	/// 小文字にした文字。
	pub key: char,
	pub shift: bool,
	pub alt: bool,
}
