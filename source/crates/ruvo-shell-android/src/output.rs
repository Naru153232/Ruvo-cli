//! ホストの処理の結果として、Java 側に頼むことを表す。
//!
//! 主な機能
//! - 描画、タイマー、キーボード、IME への通知の依頼
//! - JNI で渡す整数の配列への変換
//!
//! Engine の処理中に Java を動かすと、IME が文字を読み返して処理が重なる。そのため依頼は
//! すべてこの値にまとめ、Java 側が処理の後に受け取って反映する。

use ruvo_platform::{AutoFill, Capitalize, EnterKey, InputHints, TextInput, TextInputKind};

/// Java 側に頼むこと。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
	/// 次の画面更新で描く。
	pub frame: bool,
	/// 何ミリ秒後に起こすか。`Some(None)` は取り消し。
	pub wake: Option<Option<u32>>,
	/// 編集中の欄の切り替え。`Some(None)` は編集の終了。
	pub input: Option<Option<TextInput>>,
	/// 閉じられたキーボードを出し直す。
	pub show_keyboard: bool,
	/// IME の状態を作り直す。
	pub restart_input: bool,
	/// IME に伝える選択範囲と変換中の範囲。
	pub selection: Option<[i32; 4]>,
	/// 説明の文が変わった。
	pub status: bool,
	/// 描画面を作り直す。
	pub recreate_surface: bool,
	/// 入力欄の外で選んだ文字の位置が変わった。
	pub text_selection: bool,
	/// 編集中の欄の番号。自動入力で欄を見分ける。欄がなければ 0。
	pub field: i32,
}

/// JNI で渡す配列の長さ。Native.java の OUTPUT_SIZE と同じ値にする。
pub const ENCODED_SIZE: usize = 9;

const FRAME: i32 = 1;
const WAKE: i32 = 1 << 1;
const INPUT: i32 = 1 << 2;
const SHOW_KEYBOARD: i32 = 1 << 3;
const RESTART_INPUT: i32 = 1 << 4;
const SELECTION: i32 = 1 << 5;
const STATUS: i32 = 1 << 6;
const RECREATE_SURFACE: i32 = 1 << 7;
const TEXT_SELECTION: i32 = 1 << 8;

/// `kind` に重ねる、文字を隠す欄と複数行の欄の印。
const SECURE: i32 = 1 << 8;
const MULTILINE: i32 = 1 << 9;

impl Output {
	/// 配列に直す。並びは、印、待ち時間、欄の種類、範囲の4つ、入力の補助、欄の番号の順。値がないものは -1。
	pub fn encode(&self) -> [i32; ENCODED_SIZE] {
		let flags = [
			(self.frame, FRAME),
			(self.wake.is_some(), WAKE),
			(self.input.is_some(), INPUT),
			(self.show_keyboard, SHOW_KEYBOARD),
			(self.restart_input, RESTART_INPUT),
			(self.selection.is_some(), SELECTION),
			(self.status, STATUS),
			(self.recreate_surface, RECREATE_SURFACE),
			(self.text_selection, TEXT_SELECTION),
		];
		let flags = flags
			.iter()
			.filter(|(set, _)| *set)
			.fold(0, |all, (_, flag)| all | flag);
		let delay = self.wake.flatten();
		let delay = delay.map_or(-1, |ms| i32::try_from(ms).unwrap_or(i32::MAX));
		let kind = self.input.flatten().map_or(-1, |input| encode_kind(&input));
		let hints = self
			.input
			.flatten()
			.map_or(0, |input| encode_hints(&input.hints));
		let [start, end, from, to] = self.selection.unwrap_or([-1; 4]);

		[flags, delay, kind, start, end, from, to, hints, self.field]
	}
}

/// 欄の種類を整数に直す。Java 側の inputType の表と同じ番号にする。
fn encode_kind(input: &TextInput) -> i32 {
	let kind = match input.kind {
		TextInputKind::Text => 0,
		TextInputKind::Number => 1,
		TextInputKind::Email => 2,
		TextInputKind::Url => 3,
		TextInputKind::Phone => 4,
		TextInputKind::Search => 5,
	};
	let secure = if input.secure { SECURE } else { 0 };
	let multiline = if input.multiline { MULTILINE } else { 0 };

	kind | secure | multiline
}

/// 入力の補助を整数に直す。下から、自動入力に8ビット、確定キー、大文字化、自動修正に4ビットずつ使う。
/// 指定のない項目は 0 にする。
fn encode_hints(hints: &InputHints) -> i32 {
	let enter_key = hints.enter_key.map_or(0, |key| match key {
		EnterKey::Enter => 1,
		EnterKey::Done => 2,
		EnterKey::Go => 3,
		EnterKey::Next => 4,
		EnterKey::Previous => 5,
		EnterKey::Search => 6,
		EnterKey::Send => 7,
	});
	let capitalize = hints.capitalize.map_or(0, |capitalize| match capitalize {
		Capitalize::None => 1,
		Capitalize::Sentences => 2,
		Capitalize::Words => 3,
		Capitalize::Characters => 4,
	});
	let autocorrect = hints.autocorrect.map_or(0, |on| if on { 1 } else { 2 });
	let fill = hints.fill.map_or(0, encode_fill);

	fill | enter_key << 8 | capitalize << 12 | autocorrect << 16
}

/// 自動入力の種類を整数に直す。Autofill.java の表と同じ順にする。
fn encode_fill(fill: AutoFill) -> i32 {
	match fill {
		AutoFill::Off => 1,
		AutoFill::Username => 2,
		AutoFill::CurrentPassword => 3,
		AutoFill::NewPassword => 4,
		AutoFill::OneTimeCode => 5,
		AutoFill::Name => 6,
		AutoFill::GivenName => 7,
		AutoFill::FamilyName => 8,
		AutoFill::Email => 9,
		AutoFill::Phone => 10,
		AutoFill::Url => 11,
		AutoFill::Organization => 12,
		AutoFill::StreetAddress => 13,
		AutoFill::Region => 14,
		AutoFill::City => 15,
		AutoFill::PostalCode => 16,
		AutoFill::Country => 17,
		AutoFill::CardNumber => 18,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 何も頼まない結果は、印が 0 になる。
	#[test]
	fn encodes_nothing() {
		assert_eq!(
			Output::default().encode(),
			[0, -1, -1, -1, -1, -1, -1, 0, 0]
		);
	}

	/// 取り消しと終了は、印だけが立つ。
	#[test]
	fn distinguishes_cancellation() {
		let output = Output {
			wake: Some(None),
			input: Some(None),
			..Output::default()
		};

		assert_eq!(output.encode()[..3], [WAKE | INPUT, -1, -1]);
	}

	/// 欄の種類と範囲を決まった場所に入れる。
	#[test]
	fn encodes_values() {
		let input = TextInput {
			caret: ruvo_platform::Rect::default(),
			kind: TextInputKind::Email,
			secure: true,
			multiline: false,
			hints: Default::default(),
		};
		let output = Output {
			wake: Some(Some(16)),
			input: Some(Some(input)),
			selection: Some([1, 2, 3, 4]),
			..Output::default()
		};
		let expected = [WAKE | INPUT | SELECTION, 16, 2 | SECURE, 1, 2, 3, 4, 0, 0];

		assert_eq!(output.encode(), expected);
	}
}
