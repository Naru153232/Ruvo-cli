//! 描画面と文字入力を受け持つビュー。
//!
//! 主な機能
//! - UITextInput による、IME を含む文字入力
//! - キーボードの種類の指定と表示
//! - 表示できるものがない間の説明
//!
//! 文字と選択範囲は Engine が持ち、ここには複製しない。UIKit から聞かれるたびに読む。
//! 問い合わせへの答えの作り方は text_query.rs に分けている。

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{
	NSArray, NSAttributedStringKey, NSComparisonResult, NSDictionary, NSInteger, NSObjectProtocol,
	NSRange, NSString, NSUndoManager,
};
use objc2_ui_kit::{
	NSWritingDirection, UIGestureRecognizer, UIKeyInput, UIKeyboardType, UILabel, UIReturnKeyType,
	UITextAutocapitalizationType, UITextAutocorrectionType, UITextInput, UITextInputDelegate,
	UITextInputStringTokenizer, UITextInputTokenizer, UITextInputTraits, UITextLayoutDirection,
	UITextPosition, UITextRange, UITextSelectionRect, UITextStorageDirection, UIView,
};
use ruvo_engine::EditCommand;
use ruvo_platform::{TextInput, TextInputKind};

use super::controller::RootController;
use super::input_traits;
use super::text_types::{TextPosition, TextRange};
use super::undo::UndoManager;

/// [`TextView`] が持つ状態。
pub struct Ivars {
	pub controller: Weak<RootController>,
	pub accessibility: RefCell<super::accessibility::Accessibility>,
	/// 編集中の欄。なければキーボードを出さない。
	pub input: Cell<Option<TextInput>>,
	/// 物理キーボードの Enter が押されているか。
	pub enter_down: Cell<bool>,
	/// 押された物理キーボードの Enter を、アプリが使ったか。
	pub enter_used: Cell<bool>,
	/// UIKit 側の受け取り手。UIKit が所有するので弱参照で持つ。
	pub delegate: RefCell<Weak<ProtocolObject<dyn UITextInputDelegate>>>,
	pub status: RefCell<Option<Retained<UILabel>>>,
	/// 開発版の、画面がない間の案内。
	#[cfg(feature = "development")]
	pub welcome: RefCell<Option<super::welcome::Welcome>>,
	/// 長押しメニューの受け手。UIKit は弱参照で持つので、ここで残す。
	menu: OnceCell<Retained<super::context_menu::MenuDelegate>>,
	tokenizer: OnceCell<Retained<UITextInputStringTokenizer>>,
	undo: OnceCell<Retained<UndoManager>>,
}

ruvo_host_apple::guarded_class!(
	/// Engine の画面を表示し、文字入力を受け取る。
	// SAFETY: 上書きするメソッドは UIView の約束を守る。Drop はない。
	#[unsafe(super(UIView))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	pub struct TextView;

	impl TextView {
		/// 編集中だけキーボードを出せるようにする。
		#[unsafe(method(canBecomeFirstResponder))]
		fn can_become_first_responder(&self) -> bool {
			self.ivars().input.get().is_some()
		}

		/// 今の選択範囲で使えない命令を、メニューから除く。
		#[unsafe(method(canPerformAction:withSender:))]
		fn can_perform(&self, action: Sel, sender: Option<&AnyObject>) -> bool {
			self.can_edit(action).unwrap_or_else(|| {
				// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
				unsafe { msg_send![super(self), canPerformAction: action, withSender: sender] }
			})
		}

		/// 開いたシートを引く操作が、中身のスクロールを取り上げないようにする。
		#[unsafe(method(gestureRecognizerShouldBegin:))]
		fn should_begin(&self, recognizer: &UIGestureRecognizer) -> bool {
			let owner = self.ivars().controller.load();

			(owner.and_then(|owner| owner.sheet_allows(recognizer))).unwrap_or_else(|| {
				// SAFETY: 親クラスの同じメソッドに、受け取った引数をそのまま渡す。
				unsafe { msg_send![super(self), gestureRecognizerShouldBegin: recognizer] }
			})
		}

		/// 取り消しとやり直しの窓口を返す。UIKit がキー、3本指の操作、メニューから使う。
		#[unsafe(method_id(undoManager))]
		fn undo_manager(&self) -> Option<Retained<NSUndoManager>> {
			let manager = self.ivars().undo.get_or_init(|| UndoManager::new(self));

			Some(manager.clone().into_super())
		}

		/// 選択範囲を切り取る。物理キーボードの Command + X からも呼ばれる。
		#[unsafe(method(cut:))]
		fn cut(&self, _sender: Option<&AnyObject>) {
			self.command(EditCommand::Cut);
		}

		/// 選択範囲を写す。
		#[unsafe(method(copy:))]
		fn copy(&self, _sender: Option<&AnyObject>) {
			self.command(EditCommand::Copy);
		}

		/// クリップボードの文字を入れる。
		#[unsafe(method(paste:))]
		fn paste(&self, _sender: Option<&AnyObject>) {
			self.command(EditCommand::Paste);
		}

		/// すべて選ぶ。
		#[unsafe(method(selectAll:))]
		fn select_all(&self, _sender: Option<&AnyObject>) {
			self.command(EditCommand::SelectAll);
		}
	}

	unsafe impl NSObjectProtocol for TextView {}

	unsafe impl UITextInputTraits for TextView {
		/// 入力欄に合ったキーボードを返す。
		#[unsafe(method(keyboardType))]
		fn keyboard_type(&self) -> UIKeyboardType {
			on_panic!(UIKeyboardType::Default);
			match self.kind() {
				TextInputKind::Text => UIKeyboardType::Default,
				TextInputKind::Number => UIKeyboardType::DecimalPad,
				TextInputKind::Email => UIKeyboardType::EmailAddress,
				TextInputKind::Url => UIKeyboardType::URL,
				TextInputKind::Phone => UIKeyboardType::PhonePad,
				TextInputKind::Search => UIKeyboardType::WebSearch,
			}
		}

		/// 確定キーの表示を返す。
		#[unsafe(method(returnKeyType))]
		fn return_key_type(&self) -> UIReturnKeyType {
			on_panic!(UIReturnKeyType::Default);
			let input = self.ivars().input.get();

			input.map_or(UIReturnKeyType::Default, input_traits::return_key)
		}

		/// 自動で大文字にする所を返す。
		#[unsafe(method(autocapitalizationType))]
		fn autocapitalization_type(&self) -> UITextAutocapitalizationType {
			on_panic!(UITextAutocapitalizationType::None);
			let input = self.ivars().input.get();

			input.map_or(UITextAutocapitalizationType::None, input_traits::capitalization)
		}

		/// 綴りを自動で直すかを返す。
		#[unsafe(method(autocorrectionType))]
		fn autocorrection_type(&self) -> UITextAutocorrectionType {
			on_panic!(UITextAutocorrectionType::Default);
			let input = self.ivars().input.get();

			input.map_or(UITextAutocorrectionType::Default, input_traits::autocorrection)
		}

		/// 自動入力で入れてほしい値の種類を返す。指定がなければ nil。
		#[unsafe(method_id(textContentType))]
		fn text_content_type(&self) -> Option<Retained<NSString>> {
			self.ivars().input.get().and_then(input_traits::content_type)
		}

		/// パスワードなどの欄かを返す。true の間、OS は変換候補の学習をしない。
		#[unsafe(method(isSecureTextEntry))]
		fn is_secure(&self) -> bool {
			self.ivars().input.get().is_some_and(|input| input.secure)
		}
	}

	unsafe impl UIKeyInput for TextView {
		/// 文字があるかを返す。
		#[unsafe(method(hasText))]
		fn has_text(&self) -> bool {
			self.length() > 0
		}

		/// 確定した文字を、変換中の範囲か選択範囲と置き換える。
		#[unsafe(method(insertText:))]
		fn insert_text(&self, text: &NSString) {
			self.insert(&text.to_string());
		}

		/// 選択範囲か、直前の1文字を消す。
		#[unsafe(method(deleteBackward))]
		fn delete_backward(&self) {
			self.delete_previous();
		}
	}

	unsafe impl UITextInput for TextView {
		/// 範囲の文字を返す。
		#[unsafe(method_id(textInRange:))]
		fn text_in_range(&self, range: &UITextRange) -> Option<Retained<NSString>> {
			Some(self.substring(TextRange::range(range)))
		}

		/// 範囲を置き換える。自動修正などで呼ばれる。
		#[unsafe(method(replaceRange:withText:))]
		fn replace_range(&self, range: &UITextRange, text: &NSString) {
			let (range, text) = (TextRange::range(range), text.to_string());
			self.edit(move |engine| engine.replace_text(Some(range), &text));
		}

		/// 選択範囲を返す。
		#[unsafe(method_id(selectedTextRange))]
		fn selected_range(&self) -> Option<Retained<UITextRange>> {
			self.state().map(|state| TextRange::create(state.selection, self.mtm()))
		}

		/// 選択範囲を変える。
		#[unsafe(method(setSelectedTextRange:))]
		fn set_selected_range(&self, range: Option<&UITextRange>) {
			if let Some(range) = range {
				let range = TextRange::range(range);
				self.edit(move |engine| engine.set_selection(range));
			}
		}

		/// 変換中の範囲を返す。変換中でなければ nil。
		#[unsafe(method_id(markedTextRange))]
		fn marked_range(&self) -> Option<Retained<UITextRange>> {
			let range = self.state().and_then(|state| state.composing);
			range.map(|range| TextRange::create(range, self.mtm()))
		}

		/// 変換中の文字の書式。Engine が描くため、指定しない。
		#[unsafe(method_id(markedTextStyle))]
		fn marked_style(
			&self,
		) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
			None
		}

		/// 変換中の文字の書式の指定。使わない。
		#[unsafe(method(setMarkedTextStyle:))]
		fn set_marked_style(
			&self,
			_style: Option<&NSDictionary<NSAttributedStringKey, AnyObject>>,
		) {
		}

		/// 変換中の文字を差し替える。`selected` は変換中の文字の先頭から数える。
		#[unsafe(method(setMarkedText:selectedRange:))]
		fn set_marked_text(&self, text: Option<&NSString>, selected: NSRange) {
			let text = text.map(ToString::to_string).unwrap_or_default();
			let start = selected.location;
			let range = start..start.saturating_add(selected.length);
			self.edit(move |engine| engine.set_composing(&text, range));
		}

		/// 変換中の文字を確定する。
		#[unsafe(method(unmarkText))]
		fn unmark_text(&self) {
			self.edit(|engine| engine.finish_composing());
		}

		/// 文書の先頭を返す。
		#[unsafe(method_id(beginningOfDocument))]
		fn beginning(&self) -> Retained<UITextPosition> {
			on_panic!(TextPosition::create(0, self.mtm()));
			TextPosition::create(0, self.mtm())
		}

		/// 文書の末尾を返す。
		#[unsafe(method_id(endOfDocument))]
		fn end(&self) -> Retained<UITextPosition> {
			on_panic!(TextPosition::create(0, self.mtm()));
			TextPosition::create(self.length(), self.mtm())
		}

		/// 2つの位置の間の範囲を返す。順序は問わない。
		#[unsafe(method_id(textRangeFromPosition:toPosition:))]
		fn range_between(
			&self,
			from: &UITextPosition,
			to: &UITextPosition,
		) -> Option<Retained<UITextRange>> {
			let (from, to) = (TextPosition::index(from), TextPosition::index(to));
			Some(TextRange::create(from.min(to)..from.max(to), self.mtm()))
		}

		/// 位置をずらす。文書の外に出る場合は nil。
		#[unsafe(method_id(positionFromPosition:offset:))]
		fn position_by_offset(
			&self,
			position: &UITextPosition,
			offset: NSInteger,
		) -> Option<Retained<UITextPosition>> {
			TextPosition::index(position)
				.checked_add_signed(offset)
				.filter(|index| *index <= self.length())
				.map(|index| TextPosition::create(index, self.mtm()))
		}

		/// 見た目の向きに、文字または行を数えて移動する。
		#[unsafe(method_id(positionFromPosition:inDirection:offset:))]
		fn position_by_direction(
			&self,
			position: &UITextPosition,
			direction: UITextLayoutDirection,
			offset: NSInteger,
		) -> Option<Retained<UITextPosition>> {
			self.moved(TextPosition::index(position), direction, offset)
				.map(|index| TextPosition::create(index, self.mtm()))
		}

		/// 位置の前後を比べる。
		#[unsafe(method(comparePosition:toPosition:))]
		fn compare(&self, position: &UITextPosition, other: &UITextPosition) -> NSComparisonResult {
			on_panic!(NSComparisonResult::Same);
			TextPosition::index(position).cmp(&TextPosition::index(other)).into()
		}

		/// 位置の差を返す。
		#[unsafe(method(offsetFromPosition:toPosition:))]
		fn offset(&self, from: &UITextPosition, to: &UITextPosition) -> NSInteger {
			TextPosition::index(to) as NSInteger - TextPosition::index(from) as NSInteger
		}

		/// 変更を知らせる相手を返す。
		#[unsafe(method_id(inputDelegate))]
		fn input_delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
			self.ivars().delegate.borrow().load()
		}

		/// 変更を知らせる相手を UIKit が設定する。
		#[unsafe(method(setInputDelegate:))]
		fn set_input_delegate(&self, delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>) {
			let delegate =
				delegate.map_or_else(Weak::default, |delegate| Weak::from_retained(&delegate.retain()));
			*self.ivars().delegate.borrow_mut() = delegate;
		}

		/// 単語や文の区切りを調べるものを返す。日本語の区切りも OS の実装に任せる。
		#[unsafe(method_id(tokenizer))]
		fn tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
			// 区切りを調べるものがなければ、UIKit に有効な答えを返せない。
			on_panic!(std::process::abort());
			let tokenizer = self.ivars().tokenizer.get_or_init(|| {
				let tokenizer = UITextInputStringTokenizer::alloc(self.mtm());
				// SAFETY: このビューは UITextInput を実装している。
				unsafe { UITextInputStringTokenizer::initWithTextInput(tokenizer, self) }
			});
			ProtocolObject::from_retained(tokenizer.clone())
		}

		/// 範囲のうち、指定した向きに最も遠い位置を返す。
		#[unsafe(method_id(positionWithinRange:farthestInDirection:))]
		fn farthest(
			&self,
			range: &UITextRange,
			direction: UITextLayoutDirection,
		) -> Option<Retained<UITextPosition>> {
			let range = TextRange::range(range);
			let index = if is_backward(direction) { range.start } else { range.end };
			Some(TextPosition::create(index, self.mtm()))
		}

		/// 位置から指定した向きへ、1文字または1行広げた範囲を返す。
		#[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
		fn extending(
			&self,
			position: &UITextPosition,
			direction: UITextLayoutDirection,
		) -> Option<Retained<UITextRange>> {
			let from = TextPosition::index(position);
			self.moved(from, direction, 1)
				.map(|to| TextRange::create(from.min(to)..from.max(to), self.mtm()))
		}

		/// 書字方向を返す。判定は OS に任せる。
		#[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
		fn writing_direction(
			&self,
			_position: &UITextPosition,
			_direction: UITextStorageDirection,
		) -> NSWritingDirection {
			on_panic!(NSWritingDirection::Natural);
			NSWritingDirection::Natural
		}

		/// 書字方向の変更。対応していないため、何もしない。
		#[unsafe(method(setBaseWritingDirection:forRange:))]
		fn set_writing_direction(&self, _direction: NSWritingDirection, _range: &UITextRange) {}

		/// 範囲の1行目の矩形を返す。変換候補の表示位置に使われる。
		#[unsafe(method(firstRectForRange:))]
		fn first_rect(&self, range: &UITextRange) -> CGRect {
			self.first_rect_of(TextRange::range(range))
		}

		/// キャレットの矩形を返す。
		#[unsafe(method(caretRectForPosition:))]
		fn caret_rect(&self, position: &UITextPosition) -> CGRect {
			let index = TextPosition::index(position);
			self.first_rect_of(index..index)
		}

		/// 選択範囲の矩形を行ごとに返す。
		#[unsafe(method_id(selectionRectsForRange:))]
		fn selection_rects(&self, range: &UITextRange) -> Retained<NSArray<UITextSelectionRect>> {
			self.selection_rects_of(TextRange::range(range))
		}

		/// 点に最も近い位置を返す。
		#[unsafe(method_id(closestPositionToPoint:))]
		fn closest(&self, point: CGPoint) -> Option<Retained<UITextPosition>> {
			Some(TextPosition::create(self.index_at(point), self.mtm()))
		}

		/// 点に最も近い位置を、範囲の中から返す。
		#[unsafe(method_id(closestPositionToPoint:withinRange:))]
		fn closest_within(
			&self,
			point: CGPoint,
			range: &UITextRange,
		) -> Option<Retained<UITextPosition>> {
			let range = TextRange::range(range);
			let index = self.index_at(point).clamp(range.start, range.end);
			Some(TextPosition::create(index, self.mtm()))
		}

		/// 点にある文字の範囲を返す。
		#[unsafe(method_id(characterRangeAtPoint:))]
		fn character_at(&self, point: CGPoint) -> Option<Retained<UITextRange>> {
			self.character_range(self.index_at(point))
				.map(|range| TextRange::create(range, self.mtm()))
		}
	}
);

impl TextView {
	/// 作成する。大きさは親のビューコントローラーが決める。
	pub fn new(controller: &RootController, mtm: MainThreadMarker) -> Retained<Self> {
		let this = Self::alloc(mtm).set_ivars(Ivars {
			controller: Weak::from_retained(&controller.retain()),
			input: Cell::new(None),
			enter_down: Cell::new(false),
			enter_used: Cell::new(false),
			delegate: RefCell::default(),
			status: RefCell::new(None),
			#[cfg(feature = "development")]
			welcome: RefCell::new(None),
			accessibility: RefCell::default(),
			menu: OnceCell::new(),
			tokenizer: OnceCell::new(),
			undo: OnceCell::new(),
		});
		// SAFETY: UIView の initWithFrame: の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };

		this.setMultipleTouchEnabled(true);

		let menu = super::context_menu::attach(&this, controller);
		let _ = this.ivars().menu.set(menu);
		this
	}

	/// 編集中の欄の種類を返す。
	fn kind(&self) -> TextInputKind {
		self.ivars()
			.input
			.get()
			.map(|input| input.kind)
			.unwrap_or_default()
	}
}

/// 文書の先頭へ向かう向きかを返す。
pub fn is_backward(direction: UITextLayoutDirection) -> bool {
	matches!(
		direction,
		UITextLayoutDirection::Left | UITextLayoutDirection::Up
	)
}
