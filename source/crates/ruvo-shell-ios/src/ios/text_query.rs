//! 文字入力に関する UIKit からの問い合わせと操作を、Engine につなぐ。
//!
//! 主な機能
//! - 文字、選択範囲、矩形の読み取り
//! - 文字の挿入と削除、位置の移動
//! - キーボードの表示と、IME 以外による変更の通知
//! - 説明の表示

use std::ops::Range;

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSRange, NSString};
use objc2_ui_kit::{
	NSTextAlignment, UIColor, UILabel, UIPasteboard, UITextInputDelegate, UITextLayoutDirection,
	UITextSelectionRect, UIViewAutoresizing,
};
use ruvo_engine::{EditCommand, TextInputState};
use ruvo_platform::{
	Event, InputHints, KeyEvent, Modifiers, Point, Rect, TextInput, TextInputKind,
};

use super::controller::RootController;
use super::host::{Host, IosEngine};
use super::text_types::SelectionRect;
use super::text_view::{TextView, is_backward};

impl TextView {
	/// Engine に処理をさせる。画面が破棄された後は何もしない。
	pub fn edit(&self, action: impl FnOnce(&mut IosEngine) + 'static) {
		if let Some(controller) = self.ivars().controller.load() {
			controller.drive(move |host| action(&mut host.engine));
		}
	}

	/// 状態の読み取りや後処理を含む編集を、届いた順に行う。
	fn in_order(&self, action: impl FnOnce(&RootController) + 'static) {
		if let Some(controller) = self.ivars().controller.load() {
			controller.in_order(action);
		}
	}

	/// Engine から値を読む。UIKit は答えを待っているので、反映の途中でもその場で読む。
	fn read<R>(&self, action: impl FnOnce(&mut Host) -> R) -> Option<R> {
		let controller = self.ivars().controller.load()?;

		controller.ivars().events.with_host(&controller, action)
	}

	/// 編集中の文字と選択範囲を返す。
	pub fn state(&self) -> Option<TextInputState> {
		self.read(|host| host.engine.text_input_state())?
	}

	/// 編集中の文字を NSString で返す。
	fn document(&self) -> Retained<NSString> {
		NSString::from_str(&self.state().map(|state| state.text).unwrap_or_default())
	}

	/// 文字の長さを返す。
	pub fn length(&self) -> usize {
		self.state()
			.map_or(0, |state| state.text.encode_utf16().count())
	}

	/// 範囲の文字を返す。文書の外は切り捨てる。
	pub fn substring(&self, range: Range<usize>) -> Retained<NSString> {
		let text = self.document();
		let end = range.end.min(text.length());
		let start = range.start.min(end);

		text.substringWithRange(NSRange::new(start, end - start))
	}

	/// 確定した文字を入れる。
	pub fn insert(&self, text: &str) {
		if text == "\n" {
			self.insert_newline();
			return;
		}

		// 物理キーの Tab は、Engine が欄の移動に使う。
		if text != "\t" {
			let text = text.to_owned();

			self.edit(move |engine| engine.replace_text(None, &text));
		}
	}

	/// 改行キーを処理する。複数行の欄では改行を入れ、1行の欄ではキーだけを伝える。
	///
	/// 画面のキーボードの改行キーは文字としてしか届かないので、アプリが送信などに使えるよう、
	/// 先にキーとして渡す。物理キーなら既に渡してある。どちらも、アプリが使えば改行しない。
	fn insert_newline(&self) {
		self.in_order(|screen| {
			// 物理キーの知らせが待っていることがあるので、順番が来てから読む。
			let state = screen.text_view().ivars();
			let (is_physical, used) = (state.enter_down.get(), state.enter_used.get());

			screen.drive_now(|host| {
				let engine = &mut host.engine;

				if is_physical {
					if !used {
						engine.edit(EditCommand::InsertNewline);
					}

					return;
				}

				if !engine.handle(Event::Key(enter(true))) {
					engine.edit(EditCommand::InsertNewline);
				}

				engine.handle(Event::Key(enter(false)));
			});
		});
	}

	/// 編集中の欄で、1段取り消せるかを返す。
	pub fn can_undo(&self) -> bool {
		self.read(|host| host.engine.can_undo()).unwrap_or(false)
	}

	/// 編集中の欄で、1段やり直せるかを返す。
	pub fn can_redo(&self) -> bool {
		self.read(|host| host.engine.can_redo()).unwrap_or(false)
	}

	/// 編集の命令を行い、IME にも変更を伝える。
	pub fn command(&self, command: EditCommand) {
		self.in_order(move |screen| {
			screen.drive_now(|host| {
				host.engine.edit(command);
			});
			screen.text_view().notify_changed();
		});
	}

	/// 編集中の欄があるかを返す。
	pub fn is_editing(&self) -> bool {
		self.ivars().input.get().is_some()
	}

	/// 編集の命令を今使えるかを返す。編集の命令でなければ `None`。
	pub fn can_edit(&self, action: Sel) -> Option<bool> {
		let is_copy = action == sel!(copy:) || action == sel!(cut:);
		let is_select_all = action == sel!(selectAll:);

		if action == sel!(paste:) {
			// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
			let has_text = unsafe { UIPasteboard::generalPasteboard().hasStrings() };

			return Some(self.is_editing() && has_text);
		}

		if !is_copy && !is_select_all {
			return None;
		}

		let is_secure = self.ivars().input.get().is_some_and(|input| input.secure);
		let Some(state) = self.state() else {
			return Some(false);
		};
		let length = state.text.encode_utf16().count();

		Some(match is_copy {
			true => !is_secure && !state.selection.is_empty(),
			false => state.selection.len() < length,
		})
	}

	/// 物理キーボードの Enter が押されているかを覚える。
	pub fn track_enter(&self, events: &[KeyEvent]) {
		if let Some(event) = events.iter().rfind(|event| event.code == "Enter") {
			self.ivars().enter_down.set(event.down);
		}
	}

	/// 選択範囲か、キャレットの直前の1文字を消す。
	pub fn delete_previous(&self) {
		self.in_order(|screen| {
			// 先に届いた入力を反映した後の範囲を使う。
			if let Some(range) = screen.text_view().range_to_delete() {
				screen.drive_now(|host| host.engine.replace_text(Some(range), ""));
			}
		});
	}

	/// 削除のキーで消す範囲を返す。文書の先頭では `None`。
	fn range_to_delete(&self) -> Option<Range<usize>> {
		let mut range = self.state()?.selection;

		if range.is_empty() {
			range.start = self.step(range.start, true)?;
		}

		Some(range)
	}

	/// その位置から始まる、見た目の1文字の範囲を返す。末尾では `None`。
	///
	/// 絵文字や結合文字は、複数の UTF-16 で1文字になる。
	pub fn character_range(&self, index: usize) -> Option<Range<usize>> {
		let text = self.document();

		if index >= text.length() {
			return None;
		}

		let range = text.rangeOfComposedCharacterSequenceAtIndex(index);

		Some(range.location..range.location + range.length)
	}

	/// 1文字だけ前か後ろへ移った位置を返す。文書の外に出る場合は `None`。
	fn step(&self, index: usize, backward: bool) -> Option<usize> {
		if backward {
			self.character_range(index.checked_sub(1)?)
				.map(|range| range.start)
		} else {
			self.character_range(index).map(|range| range.end)
		}
	}

	/// 指定した向きに `count` 回移った位置を返す。左右は文字、上下は行を単位にする。
	pub fn moved(
		&self,
		index: usize,
		direction: UITextLayoutDirection,
		count: isize,
	) -> Option<usize> {
		let backward = is_backward(direction) != (count < 0);
		let vertical = matches!(
			direction,
			UITextLayoutDirection::Up | UITextLayoutDirection::Down
		);
		let mut index = index;

		for _ in 0..count.unsigned_abs() {
			index = if vertical {
				self.line_step(index, backward)?
			} else {
				self.step(index, backward)?
			};
		}

		Some(index)
	}

	/// 上か下の行の、同じ横位置に最も近い位置を返す。
	///
	/// 上に行がなければ文字の先頭、下になければ末尾へ移る。既に端にいれば `None`。
	fn line_step(&self, index: usize, up: bool) -> Option<usize> {
		let caret = self.first_rect_of(index..index);
		let height = caret.size.height;
		let y = caret.origin.y + if up { -height / 2.0 } else { height * 1.5 };
		let next = self.index_at(CGPoint::new(caret.origin.x, y));
		let moved = self.first_rect_of(next..next).origin.y - caret.origin.y;
		let expected = if up { moved < -0.5 } else { moved > 0.5 };

		if expected {
			return Some(next);
		}

		let end = if up { 0 } else { self.length() };

		(index != end).then_some(end)
	}

	/// 点に最も近い位置を返す。ビューとウィンドウの左上は一致している。
	pub fn index_at(&self, point: CGPoint) -> usize {
		let point = Point {
			x: point.x as f32,
			y: point.y as f32,
		};

		self.read(|host| host.engine.text_position_at(point))
			.unwrap_or(0)
	}

	/// 範囲の1行目の矩形を返す。得られなければキャレットの矩形を返す。
	pub fn first_rect_of(&self, range: Range<usize>) -> CGRect {
		self.read(|host| host.engine.text_rects(range).first().copied())
			.flatten()
			.or_else(|| self.ivars().input.get().map(|input| input.caret))
			.map_or(CGRect::ZERO, to_cg)
	}

	/// 選択範囲の矩形を UIKit の形で返す。
	pub fn selection_rects_of(
		&self,
		range: Range<usize>,
	) -> Retained<NSArray<UITextSelectionRect>> {
		let rects = self
			.read(|host| host.engine.text_rects(range))
			.unwrap_or_default();
		let last = rects.len().saturating_sub(1);
		let rects: Vec<_> = rects
			.into_iter()
			.enumerate()
			.map(|(i, rect)| SelectionRect::create(to_cg(rect), i == 0, i == last, self.mtm()))
			.collect();

		NSArray::from_retained_slice(&rects)
	}

	/// 編集中の欄を切り替え、キーボードを出し入れする。
	pub fn set_input(&self, input: Option<TextInput>) {
		let previous = self.ivars().input.replace(input);
		let Some(input) = input else {
			self.resignFirstResponder();
			return;
		};

		if !self.isFirstResponder() {
			self.becomeFirstResponder();
		} else if previous.is_none_or(|previous| traits(previous) != traits(input)) {
			self.reloadInputViews();
		}
	}

	/// 利用者がキーボードだけを閉じていた場合に、出し直す。
	pub fn show_keyboard(&self) {
		if self.ivars().input.get().is_some() && !self.isFirstResponder() {
			self.becomeFirstResponder();
		}
	}

	/// IME 以外が文字か選択範囲を変えたことを伝える。IME は変換の状態を作り直す。
	///
	/// 本来は変更の前後に分けて呼ぶが、Engine からは変更後にまとめて届く。
	pub fn notify_changed(&self) {
		let Some(delegate) = self.ivars().delegate.borrow().load() else {
			return;
		};
		let this = ProtocolObject::from_ref(self);

		delegate.textWillChange(Some(this));
		delegate.textDidChange(Some(this));
		delegate.selectionWillChange(Some(this));
		delegate.selectionDidChange(Some(this));
	}

	/// 説明を表示中かを返す。
	#[cfg(feature = "development")]
	pub fn has_status(&self) -> bool {
		self.ivars().status.borrow().is_some() || self.has_welcome()
	}

	/// ロゴ入りの案内を表示中かを返す。
	#[cfg(feature = "development")]
	pub fn has_welcome(&self) -> bool {
		self.ivars().welcome.borrow().is_some()
	}

	/// ロゴ入りの案内を表示し、文を入れ替える。
	#[cfg(feature = "development")]
	pub fn set_welcome(&self, message: &str) {
		// ビューの操作で UIKit が呼び返しても重ならないよう、借用を終えてから直す。
		let shown = self.ivars().welcome.borrow().clone();
		let welcome = shown.unwrap_or_else(|| {
			let welcome = super::welcome::Welcome::new(self.mtm());

			self.ivars().welcome.replace(Some(welcome.clone()));
			self.addSubview(welcome.view());
			welcome
		});

		welcome.set_message(message);
		welcome.layout(self.bounds());
		self.refresh_accessibility();
	}

	/// 直前の画面を操作できるよう、説明をセーフエリアの上端だけに表示する。`None` で消す。
	pub fn set_status(&self, message: Option<&str>) {
		// エラーや最初の画面が届いたら、案内は役目を終える。
		#[cfg(feature = "development")]
		{
			let welcome = self.ivars().welcome.take();

			if let Some(welcome) = welcome {
				welcome.view().removeFromSuperview();
				self.refresh_accessibility();
			}
		}

		let Some(message) = message else {
			let shown = self.ivars().status.take();

			if let Some(label) = shown {
				label.removeFromSuperview();
				self.refresh_accessibility();
			}

			return;
		};
		// ビューの操作で UIKit が呼び返しても重ならないよう、借用を終えてから直す。
		let shown = self.ivars().status.borrow().clone();
		let label = shown.unwrap_or_else(|| self.create_status());

		label.setText(Some(&NSString::from_str(message)));
		self.refresh_accessibility();
	}

	/// 説明のラベルを作り、控えてから画面に足す。
	fn create_status(&self) -> Retained<UILabel> {
		let label = UILabel::new(self.mtm());

		label.setFrame(self.status_frame());
		label.setAutoresizingMask(
			UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleBottomMargin,
		);
		label.setNumberOfLines(5);
		label.setTextAlignment(NSTextAlignment::Center);
		// SAFETY: 有効な色を渡している。ラベルが参照を保持する。
		unsafe { label.setTextColor(Some(&UIColor::labelColor())) };
		label.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
		// 後から足す OS の部品や動かす層より手前に出す。ラベルは操作を受けないので、下の部品は押せる。
		label.layer().setZPosition(super::moving::FRONT_Z * 2.0);
		self.ivars().status.replace(Some(label.clone()));
		self.addSubview(&label);
		label
	}

	/// 回転時にノッチやセンサーの下へ説明を移す。
	pub fn layout_status(&self) {
		#[cfg(feature = "development")]
		{
			let welcome = self.ivars().welcome.borrow().clone();

			if let Some(welcome) = welcome {
				welcome.layout(self.bounds());
			}
		}

		let shown = self.ivars().status.borrow().clone();

		if let Some(label) = shown {
			label.setFrame(self.status_frame());
		}
	}

	/// 狭い画面にもアプリの操作領域を残す。
	fn status_frame(&self) -> CGRect {
		let size = self.bounds().size;
		let insets = self.safeAreaInsets();
		let width = (size.width - insets.left - insets.right - 16.0).max(0.0);
		let height = (size.height * 0.28).min(116.0);

		CGRect::new(
			CGPoint::new(insets.left + 8.0, insets.top + 4.0),
			CGSize::new(width, height),
		)
	}
}

/// キーボードの形を決める項目。これが変わったときだけ、キーボードを作り直す。
fn traits(input: TextInput) -> (TextInputKind, bool, bool, InputHints) {
	(input.kind, input.secure, input.multiline, input.hints)
}

/// 改行キーのイベントを作る。
fn enter(down: bool) -> KeyEvent {
	KeyEvent {
		down,
		key: "Enter".into(),
		code: "Enter".into(),
		repeat: false,
		modifiers: Modifiers::default(),
	}
}

/// UIKit の矩形に直す。
fn to_cg(rect: Rect) -> CGRect {
	CGRect::new(
		CGPoint::new(rect.x.into(), rect.y.into()),
		CGSize::new(rect.width.into(), rect.height.into()),
	)
}
