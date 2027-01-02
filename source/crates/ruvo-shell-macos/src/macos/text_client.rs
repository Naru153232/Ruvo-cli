//! IME からの操作と問い合わせを Engine につなぐ。
//!
//! 主な機能
//! - 変換中の文字の表示、確定、取り消し
//! - 編集のコマンドの実行
//! - 文字、選択範囲、画面上の位置の問い合わせへの返答
//!
//! 文字と選択範囲は Engine が持ち、ここには複製しない。位置はどちらも UTF-16 で数える。

use std::ops::Range;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{AllocAnyThread, DefinedClass};
use objc2_app_kit::NSAllRomanInputSourcesLocaleIdentifier;
use objc2_foundation::{
	NSArray, NSAttributedString, NSNotFound, NSPoint, NSRange, NSRangePointer, NSRect, NSSize,
	NSString,
};
use ruvo_engine::{EditCommand, TextInputState};
use ruvo_platform::{Point, TextInput};
use ruvo_shell_macos::commands::edit_commands;

use super::view::HostView;

impl HostView {
	/// 編集中の文字と選択範囲を返す。
	fn state(&self) -> Option<TextInputState> {
		self.ivars()
			.events
			.with_host(self, |host| host.engine.text_input_state())
			.flatten()
	}

	/// 変換中かを返す。
	pub fn is_composing(&self) -> bool {
		self.state().is_some_and(|state| state.composing.is_some())
	}

	/// 元に戻せるかを返す。変換中のキーは IME に任せるので、使えないことにする。
	pub fn can_undo(&self) -> bool {
		let events = &self.ivars().events;

		events.with_host(self, |host| host.engine.can_undo()) == Some(true) && !self.is_composing()
	}

	/// やり直せるかを返す。変換中は使えないことにする。
	pub fn can_redo(&self) -> bool {
		let events = &self.ivars().events;

		events.with_host(self, |host| host.engine.can_redo()) == Some(true) && !self.is_composing()
	}

	/// 編集の命令を1つ行う。
	pub fn edit(&self, command: EditCommand) {
		self.drive(move |host| host.engine.edit(command));
	}

	/// AppKit のコマンドを行う。
	pub fn run_command(&self, selector: Sel) {
		// 先に届いた入力が選択を変えることがあるので、順番が来てから調べる。
		self.in_order(move |view| {
			let selected = view
				.state()
				.is_some_and(|state| !state.selection.is_empty());
			let name = selector.name().to_str().unwrap_or_default();

			for command in edit_commands(name, selected) {
				view.drive_now(|host| host.engine.edit(command));
			}
		});
	}

	/// 確定した文字を入れる。
	pub fn commit_text(&self, string: &AnyObject, replacement: NSRange) {
		let (text, range) = (plain_text(string), to_range(replacement));

		self.in_order(move |view| {
			view.ivars().marked.set(false);
			view.drive_now(|host| host.engine.replace_text(range, &text));
		});
	}

	/// 変換中の文字を差し替える。空の文字は、変換の取り消しになる。
	pub fn compose_text(&self, string: &AnyObject, selected: NSRange, replacement: NSRange) {
		let text = plain_text(string);
		let selected = to_range(selected).unwrap_or(0..0);

		self.in_order(move |view| {
			view.ivars().marked.set(!text.is_empty());
			// 確定済みの文字の再変換では、置き換える範囲が渡される。
			let replacement = to_range(replacement).filter(|_| !view.is_composing());

			view.drive_now(|host| {
				if let Some(range) = replacement {
					host.engine.set_selection(range);
				}

				host.engine.set_composing(&text, selected);
			});
		});
	}

	/// IME が変換を終えたことを Engine に伝える。文字は今のまま確定する。
	pub(super) fn finish_marked_text(&self) {
		self.in_order(|view| {
			view.ivars().marked.set(false);
			view.drive_now(|host| host.engine.finish_composing());
		});
	}

	/// 変換中なら、今の文字で確定し、IME にも変換が終わったことを伝える。
	pub fn commit_marked_text(&self) {
		self.in_order(|view| {
			if view.ivars().marked.replace(false) {
				if let Some(context) = view.inputContext() {
					context.discardMarkedText();
				}

				view.drive_now(|host| host.engine.finish_composing());
			}
		});
	}

	/// Engine が変換を終わらせていたら、IME にも伝える。
	///
	/// フォーカスの移動や、アプリが欄の文字を書き換えたときにあたる。アプリが同じ文字を
	/// 書き戻しただけなら変換は続いているので、IME には何も伝えない。
	pub fn sync_marked_text(&self) {
		if self.ivars().marked.get() && !self.is_composing() {
			self.ivars().marked.set(false);

			if let Some(context) = self.inputContext() {
				context.discardMarkedText();
			}
		}
	}

	/// 編集中の欄を切り替える。パスワードの欄では、日本語などの変換を使えないようにする。
	pub fn set_input(&self, input: Option<TextInput>) {
		self.ivars().input.set(input);
		let Some(context) = self.inputContext() else {
			return;
		};
		let roman = input.is_some_and(|input| input.secure).then(|| {
			// SAFETY: AppKit が用意する定数で、変更されない。
			NSArray::from_slice(&[unsafe { NSAllRomanInputSourcesLocaleIdentifier }])
		});

		context.setAllowedInputSourceLocales(roman.as_deref());
		context.invalidateCharacterCoordinates();
	}

	/// 選択範囲を返す。編集中でなければ、範囲がないことを表す値を返す。
	pub fn selection(&self) -> NSRange {
		self.state()
			.map_or(NO_RANGE, |state| to_ns(state.selection))
	}

	/// 変換中の範囲を返す。変換中でなければ、範囲がないことを表す値を返す。
	pub fn composing(&self) -> NSRange {
		self.state()
			.and_then(|state| state.composing)
			.map_or(NO_RANGE, to_ns)
	}

	/// 範囲の文字を返す。文書の外は切り捨てる。パスワードは渡さない。
	pub fn substring(
		&self,
		range: NSRange,
		actual: NSRangePointer,
	) -> Option<Retained<NSAttributedString>> {
		if self.ivars().input.get()?.secure {
			return None;
		}

		let text = NSString::from_str(&self.state()?.text);
		let range = to_range(range)?;
		let end = range.end.min(text.length());
		let range = NSRange::new(range.start, end.checked_sub(range.start)?);

		// SAFETY: AppKit は、null か、書き込める NSRange を渡す。
		unsafe { write_range(actual, range) };
		let text = text.substringWithRange(range);

		Some(NSAttributedString::initWithString(
			NSAttributedString::alloc(),
			&text,
		))
	}

	/// 範囲の1行目の矩形を、画面全体の座標で返す。得られなければキャレットの矩形を使う。
	///
	/// IME は答えをその場で使うので、列には入れずに読む。次の関数も同じ。
	pub fn screen_rect(&self, range: NSRange, actual: NSRangePointer) -> NSRect {
		let rect = to_range(range)
			.and_then(|range| {
				self.ivars()
					.events
					.with_host(self, |host| host.engine.text_rects(range).first().copied())
			})
			.flatten()
			.or_else(|| self.ivars().input.get().map(|input| input.caret));
		let (Some(rect), Some(window)) = (rect, self.window()) else {
			return NSRect::ZERO;
		};

		// SAFETY: AppKit は、null か、書き込める NSRange を渡す。
		unsafe { write_range(actual, range) };
		let rect = NSRect::new(
			NSPoint::new(rect.x.into(), rect.y.into()),
			NSSize::new(rect.width.into(), rect.height.into()),
		);

		window.convertRectToScreen(self.convertRect_toView(rect, None))
	}

	/// 画面全体の座標に最も近い文字の位置を返す。編集中でなければ NSNotFound を返す。
	pub fn index_at_screen(&self, point: NSPoint) -> usize {
		let (Some(window), Some(_)) = (self.window(), self.ivars().input.get()) else {
			return NO_RANGE.location;
		};
		let point = self.convertPoint_fromView(window.convertPointFromScreen(point), None);
		let point = Point {
			x: point.x as f32,
			y: point.y as f32,
		};

		self.ivars()
			.events
			.with_host(self, |host| host.engine.text_position_at(point))
			.unwrap_or(NO_RANGE.location)
	}
}

/// 範囲がないことを表す AppKit の値。
pub(super) const NO_RANGE: NSRange = NSRange {
	location: NSNotFound as usize,
	length: 0,
};

/// AppKit の範囲に直す。
fn to_ns(range: Range<usize>) -> NSRange {
	NSRange::new(range.start, range.end.saturating_sub(range.start))
}

/// AppKit の範囲を読む。範囲がないことを表す値なら `None`。
fn to_range(range: NSRange) -> Option<Range<usize>> {
	(range.location != NO_RANGE.location)
		.then(|| range.location..range.location.saturating_add(range.length))
}

/// 書式付きの文字列か文字列から、文字だけを取り出す。
fn plain_text(string: &AnyObject) -> String {
	if let Some(text) = string.downcast_ref::<NSAttributedString>() {
		return text.string().to_string();
	}

	let text = string.downcast_ref::<NSString>();

	text.map(ToString::to_string).unwrap_or_default()
}

/// 実際に答えた範囲を書き込む。
///
/// # Safety
///
/// `target` は null か、書き込める NSRange を指すこと。
unsafe fn write_range(target: NSRangePointer, range: NSRange) {
	if !target.is_null() {
		// SAFETY: 呼び出し条件のとおり、書き込める場所を指している。
		unsafe { target.write(range) };
	}
}
