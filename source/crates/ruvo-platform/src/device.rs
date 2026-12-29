//! ホストに依頼できる端末操作と、OS に依存しない結果。

/// 端末に備わっている機能。利用者や OS の許可は操作時にも確かめる。
#[derive(Clone, Copy, Default)]
pub struct DeviceSupport {
	pub clipboard_write: bool,
	pub haptics: bool,
}

/// 端末が用意する短い触覚フィードバックの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Impact {
	Light,
	Medium,
	Heavy,
	/// 選択している項目が変わった。
	Selection,
	/// 操作が成功した。
	Success,
	/// 注意が必要。
	Warning,
	/// 操作が失敗した。
	Error,
}

/// 値や保存先を含まない、アプリから判別可能な失敗の理由。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceError {
	Unavailable,
	Denied,
	Invalid,
	TooLarge,
	Busy,
	Timeout,
	Cancelled,
	Exists,
	Corrupt,
	Io,
}

impl DeviceError {
	/// SDK に渡す固定の名前。OS のパスやエラー本文を渡さない。
	pub fn code(self) -> &'static str {
		match self {
			Self::Unavailable => "unavailable",
			Self::Denied => "denied",
			Self::Invalid => "invalid",
			Self::TooLarge => "too_large",
			Self::Busy => "busy",
			Self::Timeout => "timeout",
			Self::Cancelled => "cancelled",
			Self::Exists => "exists",
			Self::Corrupt => "corrupt",
			Self::Io => "io",
		}
	}
}
