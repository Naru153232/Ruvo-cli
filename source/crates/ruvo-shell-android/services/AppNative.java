/** アプリの Java と Kotlin の関数の呼び出しを、APK に加えた RuvoBridge に渡す。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.os.Handler;
import android.view.View;

import org.json.JSONObject;

import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.util.HashSet;
import java.util.Set;
import java.util.function.BiConsumer;
import java.util.function.Consumer;

/**
 * アプリのネイティブコードを使うアプリと開発ホストだけがコンパイルする。
 *
 * アプリのコードはホストとは別の dex に入るので、名前で探す。見つからなければ使えないと答える。
 */
final class AppNative implements RuvoView.Service {
	/** 端末の言語に合わせる。日本語以外では英語にする。 */
	private static String text(String japanese, String english) {
		return java.util.Locale.getDefault().getLanguage().equals("ja") ? japanese : english;
	}

	private static final String BRIDGE = "dev.ruvo.RuvoBridge";

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private final Class<?> bridge;
	/** 結果を待っている番号。UI スレッドだけで使う。 */
	private final Set<Long> pending = new HashSet<>();

	/** アプリのコードがあれば、続けて届く値の受け取りも始める。 */
	AppNative(RuvoView view, Activity activity, Handler handler) {
		Class<?> found = null;

		this.view = view;
		this.activity = activity;
		this.handler = handler;

		try {
			found = Class.forName(BRIDGE);
		} catch (ClassNotFoundException missing) {
			// アプリのコードを含まない APK。
		}

		bridge = found;

		if (bridge != null) {
			Consumer<String[]> sink = event -> handler.post(
					() -> view.nativeEvent(event[0], event[1], event[2]));

			call("attach", new Class<?>[] {Activity.class, Consumer.class}, activity, sink);
		}
	}

	@Override
	public boolean available() {
		return bridge != null;
	}

	/** 使える機能の名前の JSON。 */
	@Override
	public String modules() {
		Object names = bridge == null ? null : call("modules", new Class<?>[0]);

		return names instanceof String ? (String) names : "[]";
	}

	/** UI スレッドで、部品を画面に置き直す。 */
	@Override
	public void views(String json) {
		if (bridge != null) {
			call("views", new Class<?>[] {View.class, String.class}, view, json);
		}
	}

	/** 関数は別のスレッドで動き、返事だけを UI スレッドで受け取る。 */
	@Override
	public boolean start(long token, JSONObject request) {
		if (bridge == null) {
			return false;
		}

		BiConsumer<Long, String> done = (id, reply) -> handler.post(() -> finish(id, reply));

		pending.add(token);
		call("start",
				new Class<?>[] {long.class, String.class, String.class, String.class, BiConsumer.class},
				token, request.optString("module"), request.optString("method"),
				request.optString("args"), done);
		return true;
	}

	/** 始まった関数は止められないので、返事だけを捨てる。 */
	@Override
	public void cancel(long token) {
		pending.remove(token);
	}

	@Override
	public void close() {
		pending.clear();

		if (bridge != null) {
			call("detach", new Class<?>[] {Activity.class}, activity);
		}
	}

	private void finish(long token, String reply) {
		if (pending.remove(token)) {
			view.serviceResult(token, RuvoView.Service.OK, RuvoView.Service.JSON, 0, null,
					reply.getBytes(StandardCharsets.UTF_8));
		}
	}

	/** RuvoBridge の公開された関数を呼ぶ。名前と引数は同じ版の CLI が合わせる。 */
	private Object call(String name, Class<?>[] types, Object... values) {
		try {
			Method method = bridge.getMethod(name, types);

			return method.invoke(null, values);
		} catch (ReflectiveOperationException failure) {
			throw new IllegalStateException(text("RuvoBridge の ", "Cannot call RuvoBridge.") + name + text(" を呼べません", ""), failure);
		}
	}
}
