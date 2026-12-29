//! キーボードの入力を、アプリ、編集、文字の順に渡す。
//!
//! 主な機能
//! - 押したキーと離したキーの受け渡し
//! - 入力欄の編集のショートカットと、文字の入力
//! - 入力を失ったときの、押されているキーの解放

use ruvo_desktop::editing::edit_commands;
use ruvo_engine::EditCommand;
use ruvo_platform::{Event, KeyEvent};
use winit::event::KeyEvent as NativeKey;
use winit::platform::scancode::PhysicalKeyExtScancode;

use super::keys;
use super::screen::Screen;

impl Screen {
	/// キーのイベントを処理する。
	pub fn key(&mut self, event: &NativeKey) {
		// 場所の分からないキーは番号を持たない。同時に押すことはまれなので、同じ番号で扱う。
		let id = event.physical_key.to_scancode().unwrap_or(u32::MAX);
		let name = keys::key(&event.logical_key);
		let down = event.state.is_pressed();
		let modifiers = keys::with_key(self.modifiers, &name, down);

		if !down {
			let released = self.keyboard.release(id, modifiers);

			self.send_keys(released);
			return;
		}

		// 変換中のキーは IME のものである。確定の Enter などをアプリに見せない。
		if self.composing {
			return;
		}

		let code = keys::code(event.physical_key);
		let key = self
			.keyboard
			.press(id, name, &code, event.repeat, modifiers);
		let handled = self
			.drive(|host| host.engine.handle(Event::Key(key.clone())))
			.unwrap_or(false);

		if handled || self.edit_with(&key) || self.input.is_none() {
			return;
		}

		if let Some(text) = &event.text {
			self.type_text(&key, text);
		}
	}

	/// 編集に使うキーなら、その命令を行う。編集に使ったかを返す。
	fn edit_with(&mut self, key: &KeyEvent) -> bool {
		// アプリの処理で編集中の欄が変わることがあるので、ここで調べる。
		let editing = self.input.is_some();
		let selected = self.host.as_ref().is_some_and(|host| {
			host.engine
				.text_input_state()
				.is_some_and(|state| !state.selection.is_empty())
		});
		// 入力欄の外では、表示した文字の選択とコピーだけができる。
		let commands: Vec<_> = edit_commands(key, selected)
			.into_iter()
			.filter(|command| {
				editing || matches!(command, EditCommand::Copy | EditCommand::SelectAll)
			})
			.collect();

		if commands.is_empty() {
			return false;
		}

		self.drive(|host| {
			for command in commands {
				host.engine.edit(command);
			}
		});
		true
	}

	/// キーが入力した文字を欄に入れる。制御文字とショートカットは入れない。
	fn type_text(&mut self, key: &KeyEvent, text: &str) {
		if key.modifiers.shortcut() || key.modifiers.alt || text.chars().any(char::is_control) {
			return;
		}

		self.drive(|host| host.engine.replace_text(None, text));
	}

	/// 押されているキーを忘れる。
	///
	/// ブラウザと同じく、離したことはアプリに伝えない。伝えると、フォーカスのあるボタンが
	/// 空白キーを離したものとして押されてしまう。
	pub fn forget_keys(&mut self) {
		self.keyboard.release_all();
	}

	/// キーのイベントを順に渡す。
	fn send_keys(&mut self, keys: impl IntoIterator<Item = KeyEvent>) {
		self.drive(|host| {
			for key in keys {
				host.engine.handle(Event::Key(key));
			}
		});
	}
}
