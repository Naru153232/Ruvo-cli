/** 濁点のように次の文字と組み合わさるキーを覚え、次に押したキーの文字を作る。 */
package dev.ruvo.shell;

import java.util.function.IntBinaryOperator;

/** Android に依存しないので、デスクトップの JVM で確認できる。 */
final class DeadKeys {
	/** 二つの文字を組み合わせる。組み合わせがなければ 0 を返す。 */
	private final IntBinaryOperator combine;
	/** 次の文字を待っている記号。なければ 0。 */
	private int accent;
	/** 記号を組み合わせたキー。まだなければ 0。 */
	private int composing;

	DeadKeys(IntBinaryOperator combine) {
		this.combine = combine;
	}

	/** 組み合わさるキーが押された。 */
	void press(int next) {
		accent = next;
		composing = 0;
	}

	/**
	 * 伝える文字を返す。記号は、後で押した最初のキーにだけ付き、そのキーが離されるまで残る。
	 * 先に押していたキーを離しても消えない。
	 */
	int apply(int keyCode, int unicode, boolean down) {
		if (accent == 0 || unicode == 0) {
			return unicode;
		}

		if (down && composing == 0) {
			composing = keyCode;
		}

		if (keyCode != composing) {
			return unicode;
		}

		int combined = combine.applyAsInt(accent, unicode);

		if (!down) {
			accent = 0;
			composing = 0;
		}

		return combined != 0 ? combined : unicode;
	}
}
