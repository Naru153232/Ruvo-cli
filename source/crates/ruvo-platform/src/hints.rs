//! 入力欄ごとに、アプリが OS の入力の補助へ伝える希望。
//!
//! 主な機能
//! - 確定キーの表示、大文字化、自動修正、自動入力の種類
//!
//! 名前と値は HTML に合わせる。OS は従わないことがある。

/// 指定のない項目は、欄の種類に合わせてホストが決める。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputHints {
	pub enter_key: Option<EnterKey>,
	pub capitalize: Option<Capitalize>,
	/// 綴りの自動修正をするか。
	pub autocorrect: Option<bool>,
	pub fill: Option<AutoFill>,
}

/// 確定キーに出す言葉。届くキーは、どれも `Enter` のまま変わらない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterKey {
	Enter,
	Done,
	Go,
	Next,
	Previous,
	Search,
	Send,
}

/// 自動で大文字にする所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capitalize {
	None,
	/// 文の先頭。
	Sentences,
	/// 単語の先頭。
	Words,
	/// すべての文字。
	Characters,
}

/// 自動入力で入れてほしい値の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoFill {
	/// 自動入力を使わない。
	Off,
	Username,
	CurrentPassword,
	NewPassword,
	/// 一度だけ使う確認コード。
	OneTimeCode,
	Name,
	GivenName,
	FamilyName,
	Email,
	Phone,
	Url,
	Organization,
	StreetAddress,
	/// 都道府県や州。
	Region,
	/// 市区町村。
	City,
	PostalCode,
	Country,
	CardNumber,
}
