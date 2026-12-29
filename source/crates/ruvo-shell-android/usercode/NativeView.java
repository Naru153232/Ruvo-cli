/** TSX から使える UI 部品の土台。使うアプリだけに入る。 */
package dev.ruvo;

import android.content.Context;
import android.view.View;

/**
 * ファイル名と同じ名前のクラスを、これを継いで書く。`P` は TSX の属性を受け取る型。
 */
public abstract class NativeView<P> {
	/** 表示を一度だけ作る。 */
	public abstract View create(Context context, Events events);

	/** 属性が届くたびに呼ぶ。最初の表示の直後にも呼ぶ。 */
	public abstract void update(View view, P props);

	/** 部品から TS の `on...` に値を送る窓口。 */
	public static final class Events {
		private final String source;
		private final int instance;

		Events(String type, int instance) {
			int dot = type.lastIndexOf('.');

			this.source = type.substring(dot + 1);
			this.instance = instance;
		}

		/** `send("change", value)` は、TS の `onChange` に届く。どのスレッドから呼んでもよい。 */
		public void send(String name, Object value) {
			Ruvo.emit(source, "v" + instance + "_" + name, value);
		}
	}
}
