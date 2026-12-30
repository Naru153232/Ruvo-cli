//! `ruvo dev` の実行中に、端末で 1 文字を押して操作する。
//!
//! 主な機能
//! - 再読み込み、再コンパイルしての起動し直し、再コンパイル、終了のキーを読む
//! - 端末でない場合と、裏で動かしている場合はキーを読まない

use std::io::IsTerminal;
use std::sync::mpsc::{self, Receiver, Sender};

/// キーで指示する操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
	Reload,
	Restart,
	Recompile,
	Help,
	Quit,
}

/// 押された文字に対応する操作。
fn command(key: char) -> Option<Command> {
	match key {
		'r' => Some(Command::Reload),
		'R' => Some(Command::Restart),
		'c' => Some(Command::Recompile),
		'h' | '?' => Some(Command::Help),
		'q' => Some(Command::Quit),
		_ => None,
	}
}

/// 1 回の読み取りに含まれる操作。矢印や F3 などが送る並びは、末尾の文字が
/// `R` などになるので、丸ごと読み飛ばす。
#[cfg(any(unix, test))]
fn commands(input: &[u8]) -> Vec<Command> {
	let mut found = Vec::new();
	let mut bytes = input.iter().copied();

	while let Some(byte) = bytes.next() {
		if byte != 0x1b {
			found.extend(command(char::from(byte)));
			continue;
		}

		match bytes.next() {
			// `ESC [ 1 ; 2 R` の形。英字か `~` などで終わる。
			Some(b'[') => {
				bytes.find(|next| (0x40..=0x7e).contains(next));
			}
			// `ESC O R` の形。
			Some(b'O') => {
				bytes.next();
			}
			// Alt と文字の組み合わせや、Esc だけの場合。
			_ => {}
		}
	}

	found
}

/// 使えるキーの一覧を表示する。
pub fn help() {
	eprintln!("r: reload the screen from the start");
	eprintln!("R: recompile everything and restart the app");
	eprintln!("c: recompile everything and reload");
	eprintln!("q: quit");
}

/// キーの読み取り。drop すると端末を元の状態に戻す。
pub struct Keys {
	commands: Receiver<Command>,
	#[cfg(unix)]
	_mode: Mode,
}

impl Keys {
	/// 端末の前面で動いている場合だけ読み始める。
	pub fn start() -> Option<Self> {
		if !std::io::stdin().is_terminal() {
			return None;
		}

		#[cfg(unix)]
		let mode = Mode::enter()?;

		let (sender, commands) = mpsc::channel();

		// 読み取りは入力があるまで戻らないので、別のスレッドで行い、終了は待たない。
		std::thread::spawn(move || read(&sender));

		Some(Self {
			commands,
			#[cfg(unix)]
			_mode: mode,
		})
	}

	/// 押されたキーの操作があれば返す。待たない。
	pub fn next(&self) -> Option<Command> {
		self.commands.try_recv().ok()
	}
}

/// 届いた分をまとめて読み、操作に当たるものを送る。
#[cfg(unix)]
fn read(sender: &Sender<Command>) {
	use std::io::Read;

	let mut input = std::io::stdin().lock();
	let mut buffer = [0; 64];

	while let Ok(length @ 1..) = input.read(&mut buffer) {
		for command in commands(&buffer[..length]) {
			if sender.send(command).is_err() {
				return;
			}
		}
	}
}

/// Windows のコンソールは、Enter を待たずに 1 文字を読める。
#[cfg(not(unix))]
fn read(sender: &Sender<Command>) {
	let term = console::Term::stderr();

	while let Ok(key) = term.read_key() {
		let console::Key::Char(key) = key else {
			// 端末でない出力では読めないので、繰り返さない。
			if key == console::Key::Unknown && !term.is_term() {
				break;
			}

			continue;
		};

		if let Some(command) = command(key)
			&& sender.send(command).is_err()
		{
			break;
		}
	}
}

/// Enter を待たず、押した文字を表示しない端末の状態。
///
/// Ctrl+C はそのまま効かせ、ほかのスレッドの表示が崩れないように出力の設定は変えない。
#[cfg(unix)]
struct Mode(libc::termios);

#[cfg(unix)]
impl Mode {
	/// 元の設定を覚えてから切り替える。裏で動いている場合は端末に触れない。
	fn enter() -> Option<Self> {
		// SAFETY: 標準入力の番号と、この関数が持つ構造体だけを渡す。失敗は戻り値で分かる。
		unsafe {
			if libc::tcgetpgrp(libc::STDIN_FILENO) != libc::getpgrp() {
				return None;
			}

			let mut original = std::mem::zeroed::<libc::termios>();

			if libc::tcgetattr(libc::STDIN_FILENO, &mut original) != 0 {
				return None;
			}

			let mut mode = original;

			mode.c_lflag &= !(libc::ICANON | libc::ECHO);
			mode.c_cc[libc::VMIN] = 1;
			mode.c_cc[libc::VTIME] = 0;

			if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &mode) != 0 {
				return None;
			}

			Some(Self(original))
		}
	}
}

#[cfg(unix)]
impl Drop for Mode {
	/// 端末の設定を戻す。
	fn drop(&mut self) {
		// SAFETY: `enter` で読み取った設定を、同じ標準入力に戻すだけ。
		unsafe {
			libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 大文字と小文字で操作を分け、ほかのキーは無視する。
	#[test]
	fn maps_keys() {
		assert_eq!(command('r'), Some(Command::Reload));
		assert_eq!(command('R'), Some(Command::Restart));
		assert_eq!(command('c'), Some(Command::Recompile));
		assert_eq!(command('?'), Some(Command::Help));
		assert_eq!(command('q'), Some(Command::Quit));
		assert_eq!(command('x'), None);
	}

	/// 特殊キーの並びに含まれる文字では、操作しない。
	#[test]
	fn ignores_escape_sequences() {
		assert_eq!(commands(b"\x1bOR\x1b[1;2R\x1b[A\x1br\x1b"), []);
		assert_eq!(
			commands(b"\x1b[15~r\x1bORq"),
			[Command::Reload, Command::Quit]
		);
	}
}
