/**
 * 編集中の入力欄を、Android の自動入力に公開する。
 *
 * 主な機能
 * - 欄の種類と今の文字の公開
 * - 選ばれた候補の反映
 *
 * アプリが `autoComplete` で種類を指定した欄だけを扱う。編集中でない欄の内容は渡さない。
 */
package dev.ruvo.shell;

import android.graphics.Rect;
import android.util.SparseArray;
import android.view.View;
import android.view.ViewStructure;
import android.view.autofill.AutofillManager;
import android.view.autofill.AutofillValue;

/** 描画面の中にある入力欄を、仮想の子として1つだけ見せる。番号は欄の種類と同じ。 */
final class Autofill {
	/** 種類の番号は src/output.rs の encode_fill と同じ。0 は指定なし、1 は自動入力なし。 */
	private static final int FIRST = 2;
	private static final String[][] HINTS = {
		{View.AUTOFILL_HINT_USERNAME},
		{View.AUTOFILL_HINT_PASSWORD},
		{"newPassword"},
		{"smsOTPCode"},
		{"personName", View.AUTOFILL_HINT_NAME},
		{"personGivenName"},
		{"personFamilyName"},
		{View.AUTOFILL_HINT_EMAIL_ADDRESS},
		{"phoneNumber", View.AUTOFILL_HINT_PHONE},
		{"url"},
		{"organization"},
		{"streetAddress", View.AUTOFILL_HINT_POSTAL_ADDRESS},
		{"addressRegion"},
		{"addressLocality"},
		{View.AUTOFILL_HINT_POSTAL_CODE},
		{"addressCountry"},
		{View.AUTOFILL_HINT_CREDIT_CARD_NUMBER},
	};

	private final RuvoView view;
	private final AutofillManager manager;

	/** 公開している欄の番号。自動入力の仮想 ID に使う。なければ 0。 */
	private int current;
	/** 公開中の欄の自動入力の種類。 */
	private int fill;

	private int inputType;

	/** ビューを受け取って作る。自動入力のない端末では、何もしない。 */
	Autofill(RuvoView view) {
		this.view = view;
		manager = view.getContext().getSystemService(AutofillManager.class);
		view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
	}

	/** 編集する欄が替わった。`field` は欄の番号で、0 なら欄なし。扱わない種類なら、公開をやめる。 */
	void enter(int field, int fill, int inputType) {
		boolean known = fill >= FIRST && fill < FIRST + HINTS.length;
		int next = field > 0 && known ? field : 0;

		if (manager == null) {
			return;
		}

		if (current != 0) {
			manager.notifyViewExited(view, current);
		}

		current = next;
		this.fill = known ? fill : 0;
		this.inputType = inputType;

		if (current != 0) {
			manager.notifyViewEntered(view, current, bounds(true));
		}
	}

	/** 文字が変わった。候補の絞り込みに使われる。 */
	void changed() {
		if (manager == null || current == 0) {
			return;
		}

		String text = Native.text(view.hostId(), new int[4]);

		if (text != null) {
			manager.notifyValueChanged(view, current, AutofillValue.forText(text));
		}
	}

	/** 候補を出す位置として、キャレットの行を返す。`onScreen` が偽なら、ビューの左上が原点。 */
	private Rect bounds(boolean onScreen) {
		float[] caret = new float[4];

		Native.caret(view.hostId(), caret);
		Rect bounds = new Rect((int) caret[0], (int) caret[1],
				(int) Math.ceil(caret[0] + Math.max(1, caret[2])),
				(int) Math.ceil(caret[1] + Math.max(1, caret[3])));

		if (onScreen) {
			int[] origin = new int[2];

			view.getLocationOnScreen(origin);
			bounds.offset(origin[0], origin[1]);
		}

		return bounds;
	}

	/** 編集中の欄の情報を書き込む。 */
	void describe(ViewStructure structure) {
		String text = current == 0 ? null : Native.text(view.hostId(), new int[4]);

		if (text == null) {
			return;
		}

		Rect bounds = bounds(false);
		ViewStructure field = structure.newChild(structure.addChildCount(1));

		field.setAutofillId(structure.getAutofillId(), current);
		field.setId(current, null, null, null);
		field.setClassName("android.widget.EditText");
		field.setDimens(bounds.left, bounds.top, 0, 0, bounds.width(), bounds.height());
		field.setVisibility(View.VISIBLE);
		field.setEnabled(true);
		field.setFocusable(true);
		field.setFocused(true);
		field.setInputType(inputType);
		field.setAutofillType(View.AUTOFILL_TYPE_TEXT);
		field.setAutofillHints(HINTS[fill - FIRST]);
		field.setAutofillValue(AutofillValue.forText(text));
		// 固定の文字ではなく、利用者が入れた値であることを OS に伝える。
		field.setDataIsSensitive(true);
	}

	/** 選ばれた値で、編集中の欄の文字を置き換える。別の欄への値は捨てる。 */
	void fill(SparseArray<AutofillValue> values) {
		AutofillValue value = current == 0 ? null : values.get(current);

		if (value == null || !value.isText()) {
			return;
		}

		Native.edit(view.hostId(), Native.SELECT_ALL);
		Native.commitText(view.hostId(), value.getTextValue().toString(), 1);
		view.flush();
	}
}
