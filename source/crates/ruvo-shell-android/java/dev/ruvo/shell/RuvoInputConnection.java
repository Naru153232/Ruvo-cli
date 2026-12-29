/**
 * IME と Rust 側の入力欄をつなぐ。
 *
 * 主な機能
 * - 編集中の文字の読み取り
 * - 変換、確定、削除、選択範囲の変更
 * - 実行キーと編集メニューの命令
 *
 * 文字は Rust 側だけが持つ。ここに写しを作らず、問い合わせのたびに読む。
 */
package dev.ruvo.shell;

import android.os.Bundle;
import android.text.Editable;
import android.text.TextUtils;
import android.view.KeyEvent;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CompletionInfo;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import java.util.Arrays;

/** 1つの入力欄に対する IME の接続。UI スレッドで呼ばれる。 */
final class RuvoInputConnection extends BaseInputConnection {
	private final RuvoView view;

	/** 選択範囲の始まりと終わり、変換中の範囲の始まりと終わり。 */
	private final int[] ranges = new int[4];

	/** 終わっていない beginBatchEdit の数。 */
	private int batchDepth;

	/** 別の接続に代わったか、閉じられた。遅れて届いた操作を、次の欄に適用しない。 */
	private boolean retired;

	/** ビューを受け取って作る。 */
	RuvoInputConnection(RuvoView view) {
		super(view, true);
		this.view = view;
	}

	/** 親クラスの写しは使わない。 */
	@Override
	public Editable getEditable() {
		return null;
	}

	/** 文字と範囲を読む。編集中でなければ空になる。 */
	private String read() {
		String text = Native.text(target(), ranges);

		if (text == null) {
			Arrays.fill(ranges, 0);
			return "";
		}

		return text;
	}

	/** キャレットの前の文字を返す。 */
	@Override
	public CharSequence getTextBeforeCursor(int length, int flags) {
		String text = read();
		int end = ranges[0];

		return text.substring(Math.max(0, end - Math.max(0, length)), end);
	}

	/** キャレットの後ろの文字を返す。 */
	@Override
	public CharSequence getTextAfterCursor(int length, int flags) {
		String text = read();
		int start = ranges[1];
		int rest = text.length() - start;

		return text.substring(start, start + Math.min(rest, Math.max(0, length)));
	}

	/** 選択中の文字を返す。選択していなければ null。 */
	@Override
	public CharSequence getSelectedText(int flags) {
		String text = read();

		return ranges[0] == ranges[1] ? null : text.substring(ranges[0], ranges[1]);
	}

	/** 全文と選択範囲を返す。 */
	@Override
	public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
		ExtractedText extracted = new ExtractedText();

		extracted.text = read();
		extracted.partialStartOffset = -1;
		extracted.partialEndOffset = -1;
		extracted.selectionStart = ranges[0];
		extracted.selectionEnd = ranges[1];
		return extracted;
	}

	/** 文の始まりかどうかから、大文字にするかを返す。 */
	@Override
	public int getCursorCapsMode(int modes) {
		String text = read();

		return TextUtils.getCapsMode(text, ranges[0], modes);
	}

	/** 変換中の文字を設定する。 */
	@Override
	public boolean setComposingText(CharSequence text, int cursor) {
		Native.composeText(target(), text.toString(), cursor);
		return edited();
	}

	/** 確定済みの範囲を変換中に戻す。 */
	@Override
	public boolean setComposingRegion(int start, int end) {
		Native.setComposingRegion(target(), start, end);
		return edited();
	}

	/** 変換を確定する。 */
	@Override
	public boolean finishComposingText() {
		Native.finishComposing(target());
		return edited();
	}

	/** 文字を確定する。改行だけなら、送信か改行かをアプリに選ばせる。 */
	@Override
	public boolean commitText(CharSequence text, int cursor) {
		if (TextUtils.equals(text, "\n")) {
			Native.enter(target());
		} else {
			Native.commitText(target(), text.toString(), cursor);
		}

		return edited();
	}

	/** 候補の一覧からの確定。使わない。 */
	@Override
	public boolean commitCompletion(CompletionInfo text) {
		return false;
	}

	/** 自動修正の通知。文字は commitText でも届くので、何もしない。 */
	@Override
	public boolean commitCorrection(CorrectionInfo correction) {
		return true;
	}

	/** キャレットの前後を消す。 */
	@Override
	public boolean deleteSurroundingText(int before, int after) {
		Native.deleteSurrounding(target(), before, after, false);
		return edited();
	}

	/** キャレットの前後を、コードポイントで数えて消す。 */
	@Override
	public boolean deleteSurroundingTextInCodePoints(int before, int after) {
		Native.deleteSurrounding(target(), before, after, true);
		return edited();
	}

	/** 選択範囲を変える。 */
	@Override
	public boolean setSelection(int start, int end) {
		Native.setSelection(target(), start, end);
		return edited();
	}

	/** キーボードの実行キーを伝える。 */
	@Override
	public boolean performEditorAction(int action) {
		Native.enter(target());
		return edited();
	}

	/** 全選択、コピー、切り取り、貼り付け、取り消し、やり直しを行う。 */
	@Override
	public boolean performContextMenuAction(int id) {
		int command;

		if (id == android.R.id.selectAll) {
			command = Native.SELECT_ALL;
		} else if (id == android.R.id.copy) {
			command = Native.COPY;
		} else if (id == android.R.id.cut) {
			command = Native.CUT;
		} else if (id == android.R.id.paste || id == android.R.id.pasteAsPlainText) {
			command = Native.PASTE;
		} else if (id == android.R.id.undo) {
			command = Native.UNDO;
		} else if (id == android.R.id.redo) {
			command = Native.REDO;
		} else {
			return false;
		}

		boolean used = Native.edit(target(), command);

		edited();
		return used;
	}

	/** IME が送るキーを、ほかのキーを追い越さないよう直接渡す。 */
	@Override
	public boolean sendKeyEvent(KeyEvent event) {
		return !retired && view.dispatchKeyEvent(event);
	}

	/** IME 独自の命令。対応しない。 */
	@Override
	public boolean performPrivateCommand(String action, Bundle data) {
		return false;
	}

	/** 複数の編集の始まり。終わるまで IME に範囲を知らせない。 */
	@Override
	public boolean beginBatchEdit() {
		batchDepth++;
		return true;
	}

	/** 複数の編集の終わり。まだ外側が残っていれば true を返す。 */
	@Override
	public boolean endBatchEdit() {
		if (batchDepth > 0) {
			batchDepth--;
		}

		if (batchDepth == 0) {
			view.flush();
		}

		return batchDepth > 0;
	}

	/** 接続が終わった。閉じ忘れた編集のまとまりを終わらせる。 */
	@Override
	public void closeConnection() {
		retire();
		super.closeConnection();
	}

	/** これ以後の操作を無視する。 */
	void retire() {
		retired = true;
		batchDepth = 0;
	}

	/** 操作する相手の番号を返す。使い終わった接続なら、無視される 0 を返す。 */
	private long target() {
		return retired ? 0 : view.hostId();
	}

	/** 編集のまとまりの途中かを返す。 */
	boolean isBatching() {
		return batchDepth > 0;
	}

	/** 編集の結果を反映する。 */
	private boolean edited() {
		view.flush();
		return !retired;
	}
}
