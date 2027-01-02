//! フォーカスと、入力欄の編集。文字の位置はUTF-16の単位でホストとやり取りする。

use std::ops::Range;
use std::rc::Rc;

use ruvo_platform::{
	JsEngine, NodeId, Platform, Point, Rect, TextInput, TextInputKind, TextLayout, TextPosition,
	TextSystem, Time,
};
use serde_json::{Value, json};

use crate::css::selector::State;
use crate::css::value::time_var;
use crate::edit::{EditCommand, Editor, TextInputState};
use crate::engine::Engine;
use crate::hints::{input_hints, is_secure};
use crate::hit::screen_rect;
use crate::paint::{content_rect, shown_range, shown_text, source_offset, text_origin};
use crate::tree::ElementData;

/// キャレットが点いている時間と消えている時間。アプリは [`BLINK_VAR`] で変える。
const BLINK: Time = 530.0;
/// [`BLINK`] を変える独自プロパティ。0 なら点けたままにする。
const BLINK_VAR: &str = "--ruvo-caret-blink-duration";
/// 点滅の最短の時間。ごく短い指定で、描画をくり返し続けないようにする。
const FASTEST: Time = 50.0;

/// キャレットの点滅と、ホストに伝えた入力欄。
#[derive(Default)]
pub struct Caret {
	/// 点灯を始めた時刻。フォーカスした入力欄がなければ `None`。
	since: Option<Time>,
	next: Option<Time>,
	/// 入力欄の CSS が決めた点滅の時間。指定がなければ `None`。
	pace: Option<Time>,
	/// ホストに伝えたフォーカス。
	focus: Option<NodeId>,
	/// `selectTextOnFocus` で全体を選び、まだキャレットを置かせていない欄。
	select_on_focus: Option<NodeId>,
	reported: Option<TextInput>,
}

impl Caret {
	/// 点滅を、点いた状態からやり直す。
	fn restart(&mut self, now: Time) {
		self.since = Some(now);
		self.next = self.period().map(|period| now + period);
	}

	/// 点いている時間を返す。点けたままにするなら `None`。
	fn period(&self) -> Option<Time> {
		let pace = self.pace.unwrap_or(BLINK);

		(pace > 0.0).then_some(pace.max(FASTEST))
	}

	/// 点滅の時間を変える。点滅中なら、点いた状態からやり直す。
	fn set_pace(&mut self, pace: Option<Time>, now: Time) {
		if self.pace == pace {
			return;
		}

		self.pace = pace;

		if self.since.is_some() {
			self.restart(now);
		}
	}

	/// 点滅を止める。
	fn stop(&mut self) {
		(self.since, self.next) = (None, None);
	}

	/// 次に点滅する時刻を返す。
	pub fn next_blink(&self) -> Option<Time> {
		self.next
	}

	/// 見える時刻かを返す。
	pub fn visible(&self, now: Time) -> bool {
		// 時計の誤差で、点滅の直前の値にならないようにする。
		self.since.is_some_and(|since| {
			self.period()
				.is_none_or(|period| ((now - since + 1.0) / period) as i64 % 2 == 0)
		})
	}

	/// 点滅の時刻になっていれば、次の時刻を決めて `true` を返す。
	pub fn blink(&mut self, now: Time) -> bool {
		let due = self.next.is_some_and(|next| next <= now);

		if due {
			self.next = self.period().map(|period| now + period);
		}

		due
	}
}

/// 入力欄の種類を、属性から決める。
fn input_kind(element: &ElementData) -> TextInputKind {
	// `type`、`inputMode`、`keyboardType` の順で、最初の指定を使う。
	let name = element
		.text("type")
		.filter(|name| !matches!(*name, "text" | "password"));
	let name = name.or(element.text("inputMode"));

	match name.or(element.text("keyboardType")) {
		Some("number" | "numeric" | "decimal" | "number-pad" | "decimal-pad") => {
			TextInputKind::Number
		}
		Some("email" | "email-address") => TextInputKind::Email,
		Some("url") => TextInputKind::Url,
		Some("tel" | "phone-pad") => TextInputKind::Phone,
		Some("search" | "web-search") => TextInputKind::Search,
		_ => TextInputKind::Text,
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// フォーカスを移し、アプリに伝える。
	pub(crate) fn focus(&mut self, id: Option<NodeId>, by_keyboard: bool) {
		self.change_focus(id, by_keyboard, false);
	}

	/// 子の面を閉じた後は親の編集状態を再開し、入力開始時の消去や全選択を繰り返さない。
	pub(crate) fn resume_focus(&mut self, id: NodeId) {
		self.change_focus(Some(id), false, true);
	}

	/// 入力先が変わったことを双方の要素に伝える。復帰時は元のスクロール位置を保つ。
	fn change_focus(&mut self, id: Option<NodeId>, by_keyboard: bool, resume: bool) {
		let old = self.tree.interaction.focus;

		let was_visible = std::mem::replace(&mut self.tree.interaction.focus_visible, by_keyboard);

		if old == id {
			// キーボードで選んだ要素をそのまま押しても :focus-visible は変わる。
			if was_visible != by_keyboard
				&& let Some(id) = id
			{
				self.tree
					.mark_changed_state(None, Some(id), &[State::FocusVisible]);
			}

			return;
		}

		// 確定で上限に切り詰めた文字も、アプリに伝える。
		let trimmed = old.and_then(|old| {
			let editor = self.editor(old)?;
			let before = editor.text().len();

			editor.finish_composing();

			(editor.text().len() != before).then(|| (old, editor.text().to_owned()))
		});

		if let Some((old, text)) = trimmed {
			let element = self.tree.get_mut(old).and_then(|node| node.element_mut());
			let props = &mut element.expect("確認済み").props;

			props.insert("value", Value::String(text.clone()));
			self.emit(old, "input", json!({ "value": text }));
		}

		self.tree.interaction.focus = id;

		// Ruvo の要素に移ったら、OS の部品はもう見せ続けない。
		if id.is_some() {
			self.input.typing_control = None;
			self.input.left_control = None;
		}

		self.tree.mark_changed_state(
			old,
			id,
			&[State::Focus, State::FocusVisible, State::FocusWithin],
		);
		self.input.reveal_focus = id.is_some() && !resume;
		self.input.reveal_caret = id.is_some() && !resume;

		self.input.caret.select_on_focus = None;

		if let Some(id) = id
			&& !resume
		{
			self.prepare_input(id);
		}

		if let Some(old) = old {
			if let Some(editor) = self.editor(old) {
				let value = editor.text().to_owned();

				self.emit(old, "endediting", json!({ "value": value }));
			}

			self.emit(old, "blur", Value::Null);
		}

		if let Some(id) = id {
			self.emit(id, "focus", Value::Null);
		}
	}

	/// フォーカスした欄の `clearTextOnFocus` と `selectTextOnFocus` を行う。
	fn prepare_input(&mut self, id: NodeId) {
		let Some(element) = self.tree.get_mut(id).and_then(|node| node.element_mut()) else {
			return;
		};
		let flag = |name| element.props.get(name).and_then(Value::as_bool) == Some(true);
		let (clears, selects) = (flag("clearTextOnFocus"), flag("selectTextOnFocus"));
		let Some(editor) = &mut element.editor else {
			return;
		};

		if clears && !editor.read_only && !editor.text().is_empty() {
			editor.set_text("");
			element.props.insert("value", Value::String(String::new()));
			self.tree.mark_layout(id);
			self.emit(id, "input", json!({ "value": "" }));
		} else if selects {
			editor.run(EditCommand::SelectAll);
			self.input.caret.select_on_focus = Some(id);
		}
	}

	/// 1行の欄の確定キーと、`submitBehavior` を指定した欄の改行キーで、送信を知らせる。
	/// 改行を入れさせないときは `true` を返す。
	pub(crate) fn submit_input(&mut self, repeat: bool) -> bool {
		let Some(id) = self.focused_input() else {
			return false;
		};
		let element = self.tree.get(id).and_then(|node| node.element());
		let element = element.expect("確認済み");
		let editor = element.editor.as_ref().expect("確認済み");
		let multiline = editor.is_multiline();
		let blur = match element.text("submitBehavior") {
			Some("blurAndSubmit") => true,
			Some("submit") => false,
			Some("newline") => return false,
			_ if multiline => return false,
			_ => element.props.get("blurOnSubmit").and_then(Value::as_bool) == Some(true),
		};
		let value = editor.text().to_owned();

		if !repeat {
			self.emit(id, "submitediting", json!({ "value": value }));

			// 通知の中で、アプリがフォーカスを移すことがある。
			if blur && self.focused_input() == Some(id) {
				self.focus(None, false);
			}
		}

		multiline
	}

	/// 選択範囲が `before` から変わっていれば、アプリに知らせる。
	fn report_selection(&mut self, id: NodeId, before: Range<usize>) {
		let Some(editor) = self.editor(id) else {
			return;
		};
		let range = editor.selection();

		if range != before {
			let range = editor.to_utf16(range);

			self.emit(
				id,
				"selectionchange",
				json!({ "selection": { "start": range.start, "end": range.end } }),
			);
		}
	}

	/// フォーカスを失ったら押下とキャレットを止める。編集中の値と選択は維持する。
	pub(crate) fn window_focus(&mut self, focused: bool) -> bool {
		if !focused {
			self.cancel_pointers();
		}

		if focused && self.focused_input().is_some() {
			self.input.caret.restart(self.platform.now());
		} else {
			self.input.caret.stop();
		}

		self.dirty = true;
		true
	}

	/// フォーカスした要素が変わったか消えたときに、ホストに知らせる。
	pub(crate) fn sync_focus(&mut self) {
		let focus = self.focused_input();

		if focus == self.input.caret.focus {
			return;
		}

		self.input.caret.focus = focus;
		self.dirty = true;

		if focus.is_some() {
			self.input.caret.restart(self.platform.now());
			self.input.caret.reported = None;
		} else {
			self.input.caret.stop();
			self.input.caret.reported = None;
			self.platform.set_text_input(None);
		}
	}

	/// 編集中の入力欄の CSS に、点滅の時間を合わせる。スタイルを計算した後、描く前に呼ぶ。
	pub(crate) fn sync_blink(&mut self, now: Time) {
		let Some(id) = self.focused_input() else {
			return;
		};
		let pace = (self.tree.get(id))
			.and_then(|node| time_var(&node.style.text.vars, BLINK_VAR))
			.map(Time::from);

		self.input.caret.set_pace(pace, now);
	}

	/// 編集中の入力欄の番号を返す。ホストで編集対象の要素を識別するために使う。
	pub fn focused_input(&self) -> Option<NodeId> {
		let id = self.tree.interaction.focus?;
		let element = self.tree.get(id)?.element()?;

		element.editor.is_some().then_some(id)
	}

	/// 入力欄の編集の状態を返す。
	pub(crate) fn editor(&mut self, id: NodeId) -> Option<&mut Editor> {
		self.tree.get_mut(id)?.element_mut()?.editor.as_deref_mut()
	}

	/// 文字を隠す入力欄かを返す。隠した文字は、履歴とクリップボードに残さない。
	fn is_secret(&self, id: NodeId) -> bool {
		let element = self.tree.get(id).and_then(|node| node.element());

		element.is_some_and(is_secure)
	}

	/// 元に戻せるかを返す。メニューの表示に使う。
	pub fn can_undo(&self) -> bool {
		self.focused_editor().is_some_and(Editor::can_undo)
	}

	/// やり直せるかを返す。メニューの表示に使う。
	pub fn can_redo(&self) -> bool {
		self.focused_editor().is_some_and(Editor::can_redo)
	}

	/// 編集中の入力欄の、読み取り用の状態を返す。隠す入力欄は履歴を持たない。
	fn focused_editor(&self) -> Option<&Editor> {
		let id = self.focused_input()?;

		self.tree.get(id)?.element()?.editor.as_deref()
	}

	/// フォーカスした入力欄を編集し、変わったことをアプリに伝える。
	pub(crate) fn edit_focused(&mut self, edit: impl FnOnce(&mut Editor)) -> bool {
		self.refresh_input_focus();
		let Some(id) = self.focused_input() else {
			self.settle();
			return false;
		};

		let secret = self.is_secret(id);
		let editor = self.editor(id).expect("確認済み");

		if secret {
			editor.forget_history();
		}

		let before = editor.text().to_owned();
		let selected = editor.selection();

		edit(editor);

		if secret {
			editor.forget_history();
		}

		let text = editor.text().to_owned();
		let is_multiline = editor.is_multiline();

		self.input.reveal_caret = true;
		self.input.caret.restart(self.platform.now());
		self.dirty = true;

		if text != before {
			// 同じ値が属性として戻ってきたときに、選択範囲を失わないようにする。
			let element = self.tree.get_mut(id).and_then(|node| node.element_mut());
			let props = &mut element.expect("確認済み").props;

			props.insert("value", Value::String(text.clone()));

			if is_multiline {
				self.tree.mark_layout(id);
			}

			self.emit(id, "input", json!({ "value": text }));
		}

		if let Some(editor) = self.editor(id) {
			editor.reported();
		}

		self.report_selection(id, selected);

		self.settle();
		true
	}

	/// 編集中の文字と選択範囲を返す。入力欄にフォーカスがなければ `None`。
	pub fn text_input_state(&self) -> Option<TextInputState> {
		self.focused_editor().map(Editor::state)
	}

	/// 文字を置き換え、末尾にキャレットを置く。範囲がなければ、変換中か選択中の文字を置き換える。
	pub fn replace_text(&mut self, range: Option<Range<usize>>, text: &str) {
		self.edit_focused(|editor| {
			let range = range.map(|range| editor.to_utf8(range));

			editor.replace(range, text);
		});
	}

	/// 変換中の文字を置き換える。`selection` はその文字の先頭から数える。空文字列は取り消し。
	pub fn set_composing(&mut self, text: &str, selection: Range<usize>) {
		let convert = |offset| crate::edit::utf8_offset(text, offset);
		let selection = convert(selection.start)..convert(selection.end);

		self.edit_focused(|editor| editor.compose(text, selection));
	}

	/// 変換中の文字を、そのまま確定する。
	pub fn finish_composing(&mut self) {
		self.edit_focused(Editor::finish_composing);
	}

	/// 選択範囲を変える。`end` がキャレットになるので、左へ広げた選択は `start > end` で渡す。
	/// [`Self::text_input_state`] は、向きによらず小さい方から返す。
	pub fn set_selection(&mut self, selection: Range<usize>) {
		self.edit_focused(|editor| {
			let selection = editor.to_utf8(selection);

			editor.select(selection.start, selection.end);
		});
	}

	/// 編集の命令を行い、処理したかを返す。
	/// 入力欄にフォーカスがなければ、表示した文字のコピーとすべての選択だけを行う。
	pub fn edit(&mut self, command: EditCommand) -> bool {
		let Some(id) = self.focused_input() else {
			return self.edit_selection(command);
		};
		let element = self.tree.get(id).and_then(|node| node.element());
		let element = element.expect("確認済み");
		let editor = element.editor.as_ref().expect("確認済み");
		let selected = editor.text()[editor.selection()].to_owned();
		let is_multiline = editor.is_multiline();
		let secret = self.is_secret(id);

		match command {
			EditCommand::Copy | EditCommand::Cut => {
				if selected.is_empty() || secret {
					return true;
				}

				self.platform.write_clipboard(&selected);

				if command == EditCommand::Copy {
					return true;
				}

				self.edit_focused(|editor| editor.paste(""))
			}
			EditCommand::Paste => match self.platform.read_clipboard() {
				Some(text) => self.edit_focused(|editor| editor.paste(&text)),
				None => true,
			},
			// 1行の欄では、ホストが改行のキーを別の用途に使えるようにする。
			EditCommand::InsertNewline if !is_multiline => false,
			_ if self.edit_lines(command) => true,
			_ => self.edit_focused(|editor| {
				editor.run(command);
			}),
		}
	}

	/// 入力欄の文字を配置し、画面での左上の位置と一緒に返す。
	pub(crate) fn input_layout(&mut self, id: NodeId) -> Option<(Rc<dyn TextLayout>, Point, Rect)> {
		let node = self.tree.get(id)?;
		let element = node.element()?;
		let editor = element.editor.as_ref()?;
		let shown = shown_text(element, &node.style, editor.text());
		let (paragraph, width) = editor.paragraph(&shown, &node.style);
		let layout = self.text.layout(&paragraph, width);
		let inner = content_rect(node, screen_rect(&self.tree, id));
		let origin = text_origin(node, editor, inner, layout.size().height);

		Some((layout, origin, inner))
	}

	/// UTF-16の範囲を、画面に出す文字のUTF-8の範囲にする。
	fn to_shown(&self, id: NodeId, range: Range<usize>) -> Range<usize> {
		let node = &self.tree.nodes[&id];
		let element = node.element().expect("入力欄は要素");
		let editor = element.editor.as_ref().expect("入力欄は編集の状態を持つ");

		shown_range(element, &node.style, editor.text(), editor.to_utf8(range))
	}

	/// 範囲を覆う矩形を、画面の左上を原点として返す。空の範囲ならキャレットの矩形を返す。
	pub fn text_rects(&mut self, range: Range<usize>) -> Vec<Rect> {
		let Some(id) = self.focused_input() else {
			return Vec::new();
		};
		let Some((layout, origin, _)) = self.input_layout(id) else {
			return Vec::new();
		};
		let caret = self.caret_rect(id);
		let editor = self.focused_editor().expect("確認済み");
		let is_caret = editor.to_utf8(range.clone()) == (editor.caret()..editor.caret());
		let range = self.to_shown(id, range);
		let rects = match range.is_empty() {
			// 折り返しの位置では、キャレットのある側の行を返す。
			true if is_caret => return caret.into_iter().collect(),
			true => vec![layout.caret(range.start)],
			false => layout.selection(range),
		};

		rects
			.into_iter()
			.map(|rect| rect.offset(origin.x, origin.y))
			.collect()
	}

	/// 点に最も近い文字の位置を返す。
	pub fn text_position_at(&mut self, point: Point) -> usize {
		let Some(id) = self.focused_input() else {
			return 0;
		};
		let offset = self.position_at(id, point).offset;
		let editor = self.editor(id).expect("確認済み");

		editor.to_utf16(0..offset).end
	}

	/// 点に最も近い、元の文字列での位置を返す。
	pub(crate) fn position_at(&mut self, id: NodeId, point: Point) -> TextPosition {
		let Some((layout, origin, _)) = self.input_layout(id) else {
			return TextPosition::default();
		};
		let shown = layout.position_at(Point {
			x: point.x - origin.x,
			y: point.y - origin.y,
		});
		let node = &self.tree.nodes[&id];
		let element = node.element().expect("入力欄は要素");
		let text = element.editor.as_ref().map_or("", |editor| editor.text());

		TextPosition {
			offset: source_offset(element, &node.style, text, shown.offset),
			line_end: shown.line_end,
		}
	}

	/// 点の位置にキャレットを置く。`extend` なら選択範囲を広げる。
	pub(crate) fn place_caret(&mut self, id: NodeId, point: Point, extend: bool) {
		let position = self.position_at(id, point);

		// フォーカスと同じ操作でキャレットを置くと、選んだ全体が消えてしまう。
		let keeps = self.input.caret.select_on_focus.take() == Some(id) && !extend;

		self.edit_focused(|editor| {
			editor.finish_composing();

			if keeps {
				editor.run(EditCommand::SelectAll);
			} else {
				editor.move_to(position, extend, None);
			}
		});
		self.platform.text_input_changed();
	}

	/// キャレットの位置の単語を選ぶ。
	pub(crate) fn select_word(&mut self, id: NodeId) {
		if let Some(editor) = self.editor(id) {
			let before = editor.selection();

			editor.select_word(editor.caret());
			self.dirty = true;
			self.platform.text_input_changed();
			self.report_selection(id, before);
		}
	}

	/// 入力欄なら、文字をすべて選ぶ。
	pub(crate) fn select_all_text(&mut self, id: NodeId) {
		if let Some(editor) = self.editor(id) {
			editor.run(EditCommand::SelectAll);
			self.dirty = true;
		}
	}

	/// 画面でのキャレットの矩形を返す。
	pub(crate) fn caret_rect(&mut self, id: NodeId) -> Option<Rect> {
		let (layout, origin, _) = self.input_layout(id)?;
		let node = self.tree.get(id)?;
		let element = node.element()?;
		let editor = element.editor.as_ref()?;
		let caret = editor.caret()..editor.caret();
		let position = TextPosition {
			offset: shown_range(element, &node.style, editor.text(), caret).start,
			line_end: editor.at_line_end(),
		};

		Some(layout.caret_at(position).offset(origin.x, origin.y))
	}

	/// 1行の欄で、はみ出した文字をずらしてキャレットを見せる。
	fn shift_line(&mut self, id: NodeId) {
		let Some(caret) = self.caret_rect(id) else {
			return;
		};
		let Some((layout, origin, inner)) = self.input_layout(id) else {
			return;
		};

		let caret = caret.x - origin.x;
		// 欄の右端に、キャレットの幅だけ余裕を残す。
		let room = (inner.width - 2.0).max(0.0);
		let longest = (layout.size().width - room).max(0.0);
		let editor = self.editor(id).expect("確認済み");

		editor.scroll = (editor.scroll.max(caret - room))
			.min(caret)
			.clamp(0.0, longest);
	}

	/// キャレットが見えるように文字をずらし、位置をホストに伝える。
	pub(crate) fn update_text_input(&mut self) {
		let Some(id) = self.focused_input() else {
			return;
		};
		let is_multiline = self.editor(id).expect("確認済み").is_multiline();

		let reveals = std::mem::take(&mut self.input.reveal_caret);

		if !is_multiline {
			self.shift_line(id);
		} else if reveals {
			self.reveal_caret(id);
		}

		// 欄が画面より高いときや、画面のキーボードに隠れるときは、欄の外側も動かす。
		if reveals {
			self.reveal_area(id, Self::caret_rect);
		}

		// `scroll` の通知を受けたアプリが、欄を消していることがある。
		let Some(caret) = self.caret_rect(id) else {
			return;
		};
		let element = self.tree.nodes[&id].element().expect("入力欄は要素");
		let input = TextInput {
			caret,
			kind: input_kind(element),
			secure: is_secure(element),
			multiline: is_multiline,
			hints: input_hints(element),
		};

		if self.input.caret.reported != Some(input) {
			self.input.caret.reported = Some(input);
			self.platform.set_text_input(Some(input));
		}
	}
}
