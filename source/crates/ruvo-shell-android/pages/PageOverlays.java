/**
 * Web と PDF の表示を、描画面の上の要素の位置に重ねる土台。
 *
 * 主な機能
 * - 要素ごとの表示の作成、移動、取り外し
 * - TS からの手続きの返事と、TS へのイベント
 *
 * どちらかを使うアプリと開発ホストだけがコンパイルする。すべて UI スレッドで使う。
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.os.Handler;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** 要素の番号ごとに、切り抜きの枠と表示を一組持つ。 */
abstract class PageOverlays implements RuvoView.Service {
	/** src/bridge/service.rs の失敗の番号にない「引数が正しくない」を表す。 */
	static final int INVALID = 8;
	/** イベントの大きさの上限。Engine と合わせる。 */
	private static final int MAX_EVENT = 64 * 1024;

	/** 表示の一つ。 */
	abstract class Page {
		final FrameLayout clip = new FrameLayout(activity);
		/** TS が付けた、イベントの宛先の番号。 */
		private int instance;
		private String data = "";

		/** 今の表示。作り直すことがあるので、毎回尋ねる。 */
		abstract View widget();

		/** 属性を合わせる。`allowHttp` は設定の値で、Engine が付ける。 */
		abstract void update(JSONObject props, boolean allowHttp);

		/** 画面から外した後の後始末。 */
		abstract void close();

		/** TS の `on...` に値を送る。Engine の処理と重ならないよう、次の番に送る。 */
		final void emit(String event, Object value) {
			String text = value instanceof String ? JSONObject.quote((String) value)
					: String.valueOf(value);

			if (text.getBytes(StandardCharsets.UTF_8).length > MAX_EVENT) {
				return;
			}

			handler.post(() -> {
				if (clip.getParent() != null) {
					view.nativeEvent(module, "v" + instance + "_" + event, text);
				}
			});
		}
	}

	final RuvoView view;
	final Activity activity;
	final Handler handler;
	private final String module;
	private final Map<Long, Page> pages = new HashMap<>();
	/** 返事を待っている番号。 */
	private final Set<Long> pending = new HashSet<>();
	/** すべての表示を入れる層。描画面のすぐ上に置く。 */
	private FrameLayout layer;

	PageOverlays(RuvoView view, Activity activity, Handler handler, String module) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
		this.module = module;
	}

	/** 新しい要素の表示を作る。 */
	abstract Page create();

	/** 手続きを行い、`reply` で一度だけ返事をする。 */
	abstract void call(long token, String method, JSONObject args);

	/** この機能の名前。 */
	@Override
	public final String modules() {
		return module;
	}

	@Override
	public final boolean available() {
		return true;
	}

	@Override
	public final boolean start(long token, JSONObject request) {
		pending.add(token);
		handler.post(() -> {
			if (!pending.contains(token)) {
				return;
			}

			try {
				call(token, request.optString("method"), new JSONObject(request.optString("args")));
			} catch (JSONException invalid) {
				reply(token, INVALID, "null");
			}
		});
		return true;
	}

	/** 結果を返す。`json` は成功したときの値。 */
	final void reply(long token, int code, String json) {
		if (pending.remove(token)) {
			view.serviceResult(token, code, RuvoView.Service.JSON, 0, null,
					code == RuvoView.Service.OK ? json.getBytes(StandardCharsets.UTF_8) : null);
		}
	}

	@Override
	public final void cancel(long token) {
		pending.remove(token);
	}

	/** 一覧に合わせて表示を作り、動かし、外す。ほかの機能の要素は飛ばす。 */
	@Override
	public final void views(String json) {
		Set<Long> seen = new HashSet<>();

		if (!(view.getParent() instanceof ViewGroup)) {
			return;
		}

		try {
			JSONArray items = new JSONArray(json);

			for (int at = 0; at < items.length(); at++) {
				JSONObject item = items.getJSONObject(at);

				if (item.getString("module").equals(module)) {
					seen.add(item.getLong("node"));
					show(item);
				}
			}
		} catch (JSONException broken) {
			throw new IllegalStateException(broken);
		}

		pages.entrySet().removeIf((entry) -> {
			if (seen.contains(entry.getKey())) {
				return false;
			}

			remove(entry.getValue());
			return true;
		});
	}

	/** 一つを作るか、位置と属性を合わせる。 */
	private void show(JSONObject item) throws JSONException {
		long node = item.getLong("node");
		String data = item.getString("data");
		Page page = pages.get(node);

		if (page == null) {
			page = create();
			page.clip.setClipChildren(true);
			pages.put(node, page);
			layer().addView(page.clip);
		}

		place(page, item);

		if (!page.data.equals(data)) {
			JSONObject message = new JSONObject(data);

			page.data = data;
			page.instance = message.getInt("instance");
			page.update(message.getJSONObject("props"), message.optBoolean("allowHttp"));
		}
	}

	private FrameLayout layer() {
		if (layer == null) {
			ViewGroup parent = (ViewGroup) view.getParent();

			layer = new FrameLayout(activity);
			parent.addView(layer, parent.indexOfChild(view) + 1, new FrameLayout.LayoutParams(
					ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
		}

		return layer;
	}

	/** 切り抜きの枠と表示を、画素の位置に置く。 */
	private void place(Page page, JSONObject item) throws JSONException {
		float density = activity.getResources().getDisplayMetrics().density;
		JSONArray frame = item.getJSONArray("frame");
		JSONArray area = item.getJSONArray("clip");
		View widget = page.widget();

		if (widget.getParent() == null) {
			page.clip.addView(widget);
		}

		page.clip.setVisibility(item.getBoolean("visible") ? View.VISIBLE : View.INVISIBLE);
		page.clip.setTranslationX(px(area.getDouble(0), density));
		page.clip.setTranslationY(px(area.getDouble(1), density));
		widget.setTranslationX(px(frame.getDouble(0) - area.getDouble(0), density));
		widget.setTranslationY(px(frame.getDouble(1) - area.getDouble(1), density));
		resize(page.clip, px(area.getDouble(2), density), px(area.getDouble(3), density));
		resize(widget, px(frame.getDouble(2), density), px(frame.getDouble(3), density));
	}

	/** 大きさが変わったときだけ、配置をやり直す。 */
	private static void resize(View target, int width, int height) {
		ViewGroup.LayoutParams old = target.getLayoutParams();

		if (old == null || old.width != width || old.height != height) {
			target.setLayoutParams(new FrameLayout.LayoutParams(width, height));
		}
	}

	/** 論理ピクセルを画素にする。 */
	private static int px(double value, float density) {
		return (int) Math.round(value * density);
	}

	/** 表示を外す。文字を入力していたら、入力先を描画面に戻す。 */
	private void remove(Page page) {
		boolean focused = page.clip.hasFocus();

		layer.removeView(page.clip);
		page.close();

		if (focused) {
			view.requestFocus();
		}
	}

	@Override
	public void close() {
		pending.clear();

		for (Page page : pages.values()) {
			remove(page);
		}

		pages.clear();
	}

	/** 開いてよい種類の URL か。http は設定で許したときだけ。 */
	static boolean isOpenable(android.net.Uri url, boolean allowHttp) {
		String scheme = url.getScheme() == null ? "" : url.getScheme().toLowerCase(java.util.Locale.ROOT);

		return url.getHost() != null && !url.getHost().isEmpty()
				&& (scheme.equals("https") || (scheme.equals("http") && allowHttp));
	}
}
