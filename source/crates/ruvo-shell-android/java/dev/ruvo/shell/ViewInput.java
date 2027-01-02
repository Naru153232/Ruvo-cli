// タッチ、マウス、キーを Engine へ渡し、文字選択と IME の更新順を管理する。
package dev.ruvo.shell;

import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;

/** 一つの画面の入力状態。UI スレッドだけで扱う。 */
final class ViewInput {
	final Keyboard keyboard;
	final Accessibility accessibility;
	private final RuvoView view;
	private final SelectionHandles selection;
	/** 濁点のように次の文字と組み合わさるキーの状態。 */
	private final DeadKeys deadKeys = new DeadKeys(KeyCharacterMap::getDeadChar);
	/** 最後に触れたのが、マウスではなく指かペンか。 */
	private boolean touched;

	/** Android の入力窓口を同じ描画面に結び付ける。 */
	ViewInput(RuvoView view) {
		this.view = view;
		selection = new SelectionHandles(view);
		keyboard = new Keyboard(view);
		accessibility = new Accessibility(view);
	}

	/** 選択範囲を反映してからキーボードへ通知する。 */
	void apply(int flags, int[] output) {
		if ((flags & Native.TEXT_SELECTION) != 0) {
			selection.update(touched);
		}

		keyboard.apply(flags, output);
	}

	/** 破棄する画面に選択ハンドルを残さない。 */
	void close() {
		selection.hide();
	}

	/** 指とペン、押している間のマウスの操作。 */
	boolean touch(MotionEvent event) {
		int action = event.getActionMasked();

		if (action == MotionEvent.ACTION_DOWN) {
			view.requestFocus();
			touched = event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE;
			selection.setPressing(true);
		}

		forwardTouch(event);
		return true;
	}

	/**
	 * OS の部品の上で動いた指を後ろの操作に使うなら、触れ始めから渡して true を返す。
	 *
	 * 部品で文字を入力していても、スクロールでは入力先を動かさない。
	 */
	boolean takeTouch(MotionEvent start, MotionEvent now) {
		if (!MotionReader.takeControl(view.hostId(), view, start, now)) {
			return false;
		}

		touched = true;
		selection.setPressing(true);
		MotionReader.send(view.hostId(), view, start);
		forwardTouch(now);
		return true;
	}

	/** 取り上げた指の続きを伝える。 */
	void forwardTouch(MotionEvent event) {
		int action = event.getActionMasked();

		MotionReader.send(view.hostId(), view, event);
		view.flush();

		if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
			selection.setPressing(false);
		}
	}

	/** マウスのホバー。タッチ探索を利用中は、指の下の要素を読み上げる。 */
	boolean hover(MotionEvent event) {
		if (accessibility.explore(event)) {
			return true;
		}

		return mouseButton(event);
	}

	/** ボタンの押下、解放またはホバーを伝える。 */
	boolean mouseButton(MotionEvent event) {
		MotionReader.send(view.hostId(), view, event);
		view.flush();
		return true;
	}

	/** ホイールを伝え、アプリが移動に使ったかを返す。 */
	boolean scroll(MotionEvent event) {
		boolean used = MotionReader.scroll(view.hostId(), view, event);

		view.flush();
		return used;
	}

	/** キーを伝え、使われたかを返す。 */
	boolean key(int keyCode, KeyEvent event, boolean down) {
		int unicode = event.getUnicodeChar();

		if ((unicode & KeyCharacterMap.COMBINING_ACCENT) != 0) {
			if (down) {
				deadKeys.press(unicode & KeyCharacterMap.COMBINING_ACCENT_MASK);
			}

			return true;
		}

		unicode = deadKeys.apply(keyCode, unicode, down);

		boolean used =
				Native.key(
						view.hostId(),
						keyCode,
						unicode,
						event.getMetaState(),
						down,
						event.getRepeatCount());

		view.flush();
		return used;
	}
}
