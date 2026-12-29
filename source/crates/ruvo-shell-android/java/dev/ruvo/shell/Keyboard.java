/**
 * ソフトウェアキーボードと IME への通知を担当する。
 *
 * 主な機能
 * - キーボードの種類の指定と、出し入れ
 * - IME に伝える選択範囲と変換中の範囲
 * - 確定キー、大文字化、自動修正の指定
 */
package dev.ruvo.shell;

import android.content.Context;
import android.os.Build;
import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/** 編集中の欄の種類と、IME とのやり取り。 */
final class Keyboard {
	/** 欄の種類に重なる印。src/output.rs と同じ値にする。 */
	private static final int SECURE = 1 << 8;
	private static final int MULTILINE = 1 << 9;

	private final RuvoView view;
	private final InputMethodManager manager;
	private final Autofill autofill;

	/** 編集中の欄の種類。編集中でなければ -1。 */
	private int kind = -1;

	/** アプリが指定した入力の補助。並びは src/output.rs の encode_hints と同じ。 */
	private int hints;

	private RuvoInputConnection connection;

	/** ビューを受け取って作る。 */
	Keyboard(RuvoView view) {
		this.view = view;
		Context context = view.getContext();

		manager = (InputMethodManager) context.getSystemService(Context.INPUT_METHOD_SERVICE);
		autofill = new Autofill(view);
	}

	/** 自動入力の窓口を返す。 */
	Autofill autofill() {
		return autofill;
	}

	/** 編集中の欄があるかを返す。 */
	boolean isEditing() {
		return kind != -1;
	}

	/** IME の接続を作る。編集中でなければ null。 */
	InputConnection connect(EditorInfo info) {
		if (connection != null) {
			// キーボードの切り替えなどで、変換の途中のまま新しい IME に代わることがある。
			connection.retire();
			connection = null;
			Native.finishComposing(view.hostId());
			view.post(view::flush);
		}

		if (!isEditing()) {
			return null;
		}

		info.inputType = inputType();
		info.imeOptions =
				EditorInfo.IME_FLAG_NO_FULLSCREEN
						| EditorInfo.IME_FLAG_NO_EXTRACT_UI
						| imeAction();
		int[] ranges = new int[4];
		String text = Native.text(view.hostId(), ranges);

		if (text != null) {
			info.initialSelStart = ranges[0];
			info.initialSelEnd = ranges[1];

			if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
				info.setInitialSurroundingText(text);
			}
		}

		connection = new RuvoInputConnection(view);
		return connection;
	}

	/** Rust 側の依頼を反映する。 */
	void apply(int flags, int[] output) {
		boolean changed = (flags & Native.INPUT) != 0;

		if (changed) {
			kind = output[Native.OUT_INPUT_KIND];
			hints = output[Native.OUT_INPUT_HINTS];
		}

		if (changed && isEditing() && !view.isFocused()) {
			// アプリが Ruvo の欄を選んだときに、OS の部品がまだ入力先になっていることがある。
			view.requestFocus();
		}

		if (changed || (flags & Native.RESTART_INPUT) != 0) {
			manager.restartInput(view);
		} else if ((flags & Native.SELECTION) != 0) {
			int i = Native.OUT_SELECTION;

			manager.updateSelection(view, output[i], output[i + 1], output[i + 2], output[i + 3]);
		}

		// OS の部品が編集を始めたために終わったときは、その部品が開いたキーボードを閉じない。
		if (changed && !isEditing() && !view.isControlTyping()) {
			manager.hideSoftInputFromWindow(view.getWindowToken(), 0);
		} else if (isEditing() && (changed || (flags & Native.SHOW_KEYBOARD) != 0)) {
			manager.showSoftInput(view, 0);
		}

		if (changed) {
			int field = isEditing() ? output[Native.OUT_FIELD] : 0;

			autofill.enter(field, hints & 0xff, inputType());
		} else if ((flags & (Native.RESTART_INPUT | Native.SELECTION)) != 0) {
			autofill.changed();
		}
	}

	/** OS の部品の編集が終わった後に、編集中の欄がなければキーボードを閉じる。 */
	void leave() {
		if (!isEditing()) {
			manager.hideSoftInputFromWindow(view.getWindowToken(), 0);
		}
	}

	/** 編集のまとまりの途中かを返す。 */
	boolean isBatching() {
		return connection != null && connection.isBatching();
	}

	/** 欄の種類を Android の inputType に直す。番号は src/output.rs の encode_kind と同じ。 */
	private int inputType() {
		boolean secure = (kind & SECURE) != 0;
		int text = InputType.TYPE_CLASS_TEXT;

		switch (kind & 0xff) {
			case 1:
				int number = InputType.TYPE_CLASS_NUMBER;

				return secure
						? number | InputType.TYPE_NUMBER_VARIATION_PASSWORD
						: number
								| InputType.TYPE_NUMBER_FLAG_DECIMAL
								| InputType.TYPE_NUMBER_FLAG_SIGNED;
			case 4:
				return InputType.TYPE_CLASS_PHONE;
			case 2:
				text |= InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
				break;
			case 3:
				text |= InputType.TYPE_TEXT_VARIATION_URI;
				break;
			default:
				break;
		}

		if (secure) {
			return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
		}

		text |= capitalization() | correction();
		return (kind & MULTILINE) != 0 ? text | InputType.TYPE_TEXT_FLAG_MULTI_LINE : text;
	}

	/** 大文字にする所を選ぶ。文章以外では、指定がなければ何もしない。 */
	private int capitalization() {
		switch (hints >> 12 & 0xf) {
			case 0: return (kind & 0xff) == 0 ? InputType.TYPE_TEXT_FLAG_CAP_SENTENCES : 0;
			case 2: return InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
			case 3: return InputType.TYPE_TEXT_FLAG_CAP_WORDS;
			case 4: return InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS;
			default: return 0;
		}
	}

	/** 自動修正の有無を選ぶ。指定がなければ、欄の種類からキーボードが決める。 */
	private int correction() {
		switch (hints >> 16 & 0xf) {
			case 1: return InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
			case 2: return InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
			default: return 0;
		}
	}

	/** 実行キーの表示を選ぶ。 */
	private int imeAction() {
		// 複数行の欄でも、改行以外の表示を指定されたら実行キーを出す。
		switch (hints >> 8 & 0xf) {
			case 1: return EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_ENTER_ACTION;
			case 2: return EditorInfo.IME_ACTION_DONE;
			case 3: return EditorInfo.IME_ACTION_GO;
			case 4: return EditorInfo.IME_ACTION_NEXT;
			case 5: return EditorInfo.IME_ACTION_PREVIOUS;
			case 6: return EditorInfo.IME_ACTION_SEARCH;
			case 7: return EditorInfo.IME_ACTION_SEND;
			default: break;
		}

		if ((kind & MULTILINE) != 0) {
			return EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_ENTER_ACTION;
		}

		return (kind & 0xff) == 5 ? EditorInfo.IME_ACTION_SEARCH : EditorInfo.IME_ACTION_DONE;
	}
}
