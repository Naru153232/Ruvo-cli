//! 許可の確認から測位までの順序を管理する。
//!
//! 主な機能
//! - 一度に一件だけの受け付け
//! - 許可待ちと測位中の区別
//! - 中止した依頼や、古い応答の破棄
//!
//! OS には触れない。Mac 以外でも順序を試験できるよう、Core Location の呼び出しから分けている。

use ruvo_platform::{DeviceError, LocationPermission};

/// 受け付けた依頼がどこまで進んだか。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
	/// 許可状態をまだ調べていない。
	Accepted,
	/// 許可画面への回答を待っている。
	Asking,
	/// OS に測位を頼んだ。
	Locating,
}

/// 次に OS へ頼むこと。
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
	/// 何もせずに待つ。
	Wait,
	/// 許可画面を出す。
	Ask,
	/// 一回だけ測位する。
	Locate,
	/// 位置を求めずに失敗を返す。依頼は終わっている。
	Fail(DeviceError),
}

/// 未完了の依頼。座標は保持しない。
#[derive(Default)]
pub struct Flow {
	current: Option<(u64, Phase)>,
}

impl Flow {
	/// 空の状態で始める。
	pub const fn new() -> Self {
		Self { current: None }
	}

	/// 依頼を受け付ける。先の依頼が終わっていなければ断る。
	pub fn accept(&mut self, token: u64) -> Result<(), DeviceError> {
		if self.current.is_some() {
			return Err(DeviceError::Busy);
		}

		self.current = Some((token, Phase::Accepted));
		Ok(())
	}

	/// 受け付けた依頼を始める。その間に中止されていれば何もしない。
	pub fn begin(&mut self, token: u64, permission: LocationPermission) -> Step {
		if self.current != Some((token, Phase::Accepted)) {
			return Step::Wait;
		}

		if permission == LocationPermission::Prompt {
			self.current = Some((token, Phase::Asking));
			return Step::Ask;
		}

		self.decide(token, permission)
	}

	/// 許可状態の変化を反映する。OS は、変化がなくても準備できたときに一度知らせてくる。
	pub fn permission_changed(&mut self, permission: LocationPermission) -> Step {
		match self.current {
			Some((token, Phase::Asking)) if permission != LocationPermission::Prompt => {
				self.decide(token, permission)
			}
			// 測位中に設定で拒否されたら、結果を待たない。
			Some((token, Phase::Locating)) if permission == LocationPermission::Denied => {
				self.decide(token, permission)
			}
			_ => Step::Wait,
		}
	}

	/// 測位の応答を受けてよいかを返し、よければ依頼を終える。許可待ちの間に届いた応答は捨てる。
	pub fn finish(&mut self) -> bool {
		self.current
			.take_if(|(_, phase)| *phase == Phase::Locating)
			.is_some()
	}

	/// 処理の途中で失敗したときに、番号を問わず今の依頼を終える。依頼があったかを返す。
	pub fn abandon(&mut self) -> bool {
		self.current.take().is_some()
	}

	/// 番号の合う依頼を取り消す。取り消したかを返す。
	pub fn cancel(&mut self, token: u64) -> bool {
		self.current.take_if(|(id, _)| *id == token).is_some()
	}

	/// 許可されたときだけ測位へ進み、それ以外では依頼を終える。
	fn decide(&mut self, token: u64, permission: LocationPermission) -> Step {
		if permission == LocationPermission::Granted {
			self.current = Some((token, Phase::Locating));
			return Step::Locate;
		}

		self.current = None;
		Step::Fail(if permission == LocationPermission::Denied {
			DeviceError::Denied
		} else {
			DeviceError::Unavailable
		})
	}
}
