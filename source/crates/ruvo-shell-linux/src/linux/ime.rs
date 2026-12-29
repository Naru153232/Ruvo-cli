//! 入力メソッド（IME）からの操作を Engine につなぐ。
//!
//! 主な機能
//! - 変換中の文字の表示、確定、取り消し
//! - 候補を出す位置と、変換を使えるかの通知
//!
//! 文字と選択範囲は Engine が持ち、ここには複製しない。Engine には UTF-16 の位置で渡す。

use std::ops::Range;

use ruvo_platform::TextInput;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::Ime;

use super::screen::Screen;

impl Screen {
	/// IME の出来事を処理する。
	pub fn ime(&mut self, event: Ime) {
		match event {
			Ime::Enabled => {}
			Ime::Preedit(text, cursor) => self.compose_text(&text, cursor),
			Ime::Commit(text) => {
				self.composing = false;

				if self.input.is_some() {
					self.drive(|host| host.engine.replace_text(None, &text));
				}
			}
			Ime::Disabled => self.finish_composing(),
		}
	}

	/// 変換中の文字を差し替える。空の文字は、変換の取り消しになる。
	fn compose_text(&mut self, text: &str, cursor: Option<(usize, usize)>) {
		// 変換していないときの空の知らせを渡すと、選択中の文字を消してしまう。
		if self.input.is_none() || (text.is_empty() && !self.composing) {
			return;
		}

		let selected = utf16_range(text, cursor);

		// アプリが変換をやめさせたことを `drive` の中で調べるので、先に決めておく。
		self.composing = !text.is_empty();
		self.drive(|host| host.engine.set_composing(text, selected));
	}

	/// 変換中なら、今の文字で確定する。
	fn finish_composing(&mut self) {
		if std::mem::take(&mut self.composing) {
			self.drive(|host| host.engine.finish_composing());
		}
	}

	/// 変換中なら、今の文字で確定し、IME にも変換が終わったことを伝える。
	pub fn commit_composing(&mut self) {
		if self.composing {
			self.finish_composing();
			self.reset_ime();
		}
	}

	/// Engine が変換を終わらせていたら、IME にも伝える。
	///
	/// フォーカスの移動や、アプリが欄の文字を書き換えたときにあたる。
	pub fn sync_composing(&mut self) {
		if !self.composing {
			return;
		}

		let continues = self.host.as_ref().is_some_and(|host| {
			host.engine
				.text_input_state()
				.is_some_and(|state| state.composing.is_some())
		});

		if !continues {
			self.composing = false;
			self.reset_ime();
		}
	}

	/// IME の変換中の状態を捨てる。winit には捨てる操作がないので、いったん使えなくする。
	fn reset_ime(&self) {
		if self.input.is_some_and(uses_ime) {
			self.window.set_ime_allowed(false);
			self.window.set_ime_allowed(true);
			self.move_ime();
		}
	}

	/// 編集中の欄を切り替える。パスワードの欄では変換を使えないようにする。
	pub fn set_input(&mut self, input: Option<TextInput>) {
		let before = self.input.is_some_and(uses_ime);
		let after = input.is_some_and(uses_ime);

		self.input = input;

		if before != after {
			self.window.set_ime_allowed(after);
		}

		if after {
			self.move_ime();
		}
	}

	/// 候補の表示がキャレットを隠さないように、その位置を伝える。
	fn move_ime(&self) {
		let Some(input) = self.input else {
			return;
		};
		let caret = input.caret;

		self.window.set_ime_cursor_area(
			LogicalPosition::new(caret.x, caret.y),
			LogicalSize::new(caret.width.max(1.0), caret.height),
		);
	}
}

/// 変換を使える欄かを返す。
fn uses_ime(input: TextInput) -> bool {
	!input.secure
}

/// 変換中の文字の中のバイトの範囲を、UTF-16 の範囲に直す。範囲がなければ末尾にする。
fn utf16_range(text: &str, cursor: Option<(usize, usize)>) -> Range<usize> {
	let convert = |offset: usize| {
		let before = text.get(..offset).unwrap_or(text);

		before.encode_utf16().count()
	};
	let (start, end) = cursor.unwrap_or((text.len(), text.len()));

	convert(start)..convert(end)
}
