/** 実行時の許可が要る機能 (連絡先とカレンダー) の窓口に共通する、許可、順番、返事の処理。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Handler;

import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** 連絡先とカレンダーの窓口の土台。どちらかを使うアプリだけがコンパイルする。 */
abstract class PermissionService implements RuvoView.Service {
	/** src/bridge/service.rs の失敗の番号にない「引数が正しくない」を表す。 */
	static final int INVALID = 8;

	/** 返事にできる失敗。 */
	static final class Failure extends Exception {
		final int code;

		Failure(int code) {
			this.code = code;
		}
	}

	final RuvoView view;
	final Activity activity;
	final Handler handler;
	private final ExecutorService worker = Executors.newSingleThreadExecutor();
	/** 返事を待っている番号。UI スレッドだけで使う。 */
	private final Set<Long> pending = new HashSet<>();
	/** 許可画面の要求の番号。窓口ごとに違う。 */
	private final int permissionCode;
	/** 許可画面の結果を待つ処理。同時に一つだけ。 */
	private Runnable asking;

	PermissionService(RuvoView view, Activity activity, Handler handler, int permissionCode) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
		this.permissionCode = permissionCode;
	}

	/** この機能の名前。 */
	abstract String module();

	/** この手続きの前に要る権限。要らなければ空。 */
	abstract String[] permissions(String method, JSONObject args) throws Failure;

	/** 別のスレッドで手続きを行い、返す値を作る。 */
	abstract Object perform(String method, JSONObject args) throws Exception;

	@Override
	public boolean available() {
		return true;
	}

	/** 受け付けた後、まだ尋ねていない権限があれば先に許可画面を出す。 */
	@Override
	public boolean start(long token, JSONObject request) {
		pending.add(token);
		handler.post(() -> begin(token, request));
		return true;
	}

	/** 土台を通さずに始めた依頼の返事を待つ。 */
	final void expect(long token) {
		pending.add(token);
	}

	private void begin(long token, JSONObject request) {
		if (!pending.contains(token)) {
			return;
		}

		try {
			String method = request.optString("method");
			String text = request.optString("args", "null");
			JSONObject args = "null".equals(text) ? new JSONObject() : new JSONObject(text);
			String[] needed = permissions(method, args);

			if (granted(needed)) {
				run(token, method, args);
				return;
			}

			// 一度断られた権限は、尋ね直さない。
			if (asked(needed)) {
				answerWithout(token, method, args);
				return;
			}

			if (asking != null) {
				reply(token, RuvoView.Service.IO, null);
				return;
			}

			asking = () -> {
				if (!pending.contains(token)) {
					return;
				}

				if (granted(needed)) {
					run(token, method, args);
				} else {
					answerWithout(token, method, args);
				}
			};
			remember(needed);
			activity.requestPermissions(needed, permissionCode);
		} catch (Failure failure) {
			reply(token, failure.code, null);
		} catch (JSONException invalid) {
			reply(token, INVALID, null);
		} catch (RuntimeException failure) {
			reply(token, RuvoView.Service.IO, null);
		}
	}

	/** 許可がないときの返事。許可を尋ねる手続きは false、ほかは拒否。 */
	private void answerWithout(long token, String method, JSONObject args) {
		if ("requestAccess".equals(method)) {
			reply(token, RuvoView.Service.OK, false);
		} else {
			reply(token, RuvoView.Service.DENIED, null);
		}
	}

	/** 内容は記録せず、結果の種類だけを返す。 */
	private void run(long token, String method, JSONObject args) {
		worker.execute(() -> {
			Object value = null;
			int code = RuvoView.Service.OK;

			try {
				value = perform(method, args);
			} catch (Failure failure) {
				code = failure.code;
			} catch (SecurityException denied) {
				code = RuvoView.Service.DENIED;
			} catch (JSONException | IllegalArgumentException invalid) {
				code = INVALID;
			} catch (Exception failure) {
				code = RuvoView.Service.IO;
			}

			Object result = value;
			int answer = code;

			handler.post(() -> reply(token, answer, result));
		});
	}

	/** 値を JSON の文字列にして、待っている番号にだけ返す。 */
	final void reply(long token, int code, Object value) {
		if (!pending.remove(token)) {
			return;
		}

		String text = value == null ? "null" : value instanceof String
				? JSONObject.quote((String) value) : value.toString();

		view.serviceResult(token, code, RuvoView.Service.JSON, 0, null,
				code == RuvoView.Service.OK ? text.getBytes(StandardCharsets.UTF_8) : null);
	}

	/** この番号の返事をまだ待っているか。 */
	final boolean waiting(long token) {
		return pending.contains(token);
	}

	final boolean granted(String... names) {
		for (String name : names) {
			if (activity.checkSelfPermission(name) != PackageManager.PERMISSION_GRANTED) {
				return false;
			}
		}

		return true;
	}

	/** この権限を尋ねたことがあるか。OS は「未確認」と「拒否」を区別して教えない。 */
	final boolean asked(String... names) {
		for (String name : names) {
			if (!activity.getSharedPreferences("ruvo-permissions", Context.MODE_PRIVATE)
					.getBoolean(name, false)) {
				return false;
			}
		}

		return true;
	}

	private void remember(String[] names) {
		for (String name : names) {
			activity.getSharedPreferences("ruvo-permissions", Context.MODE_PRIVATE)
					.edit().putBoolean(name, true).apply();
		}
	}

	/** 許可画面の結果を受け取る。この窓口の要求でなければ false。 */
	@Override
	public boolean permissionResult(int code) {
		if (code != permissionCode) {
			return false;
		}

		Runnable next = asking;

		asking = null;

		if (next != null) {
			next.run();
		}

		return true;
	}

	@Override
	public void cancel(long token) {
		pending.remove(token);
	}

	@Override
	public void close() {
		pending.clear();
		asking = null;
		worker.shutdown();
	}
}
