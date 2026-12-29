/** アプリの Java と Kotlin のコードから使う窓口。使うアプリだけに入る。 */
package dev.ruvo;

import android.app.Activity;

/** 画面の取得と、TS への値の送信。 */
public final class Ruvo {
	private Ruvo() {}

	/** 今の画面。閉じた後は null。 */
	public static Activity activity() {
		return RuvoBridge.activity();
	}

	/**
	 * TS の onEvent(名前, ...) に値を送る。どのスレッドから呼んでもよい。
	 *
	 * @param source 送り元のクラス。TS が import したファイルと同じ名前のもの
	 * @param value 数、文字列、真偽値、配列、List、Map、JSONObject、JSONArray、または null
	 */
	public static void emit(Class<?> source, String name, Object value) {
		emit(source.getSimpleName(), name, value);
	}

	/** クラスの外から送るとき、TS が import したファイルの名前を文字列で指定する。 */
	public static void emit(String source, String name, Object value) {
		RuvoBridge.emit("app_" + source, name, value);
	}
}
