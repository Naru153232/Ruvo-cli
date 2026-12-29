/**
 * Engine が計算した表示データを、ホーム画面に渡せる RemoteViews へ移す。
 *
 * 部品が1つだけの配置ファイルを入れ子にする。配置ファイルは ruvo-android-package の widgets.rs が
 * 作るので、名前の付け方を合わせる。大きさの指定と角丸は API 31 以降でだけ使える。
 */
package dev.ruvo.shell;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Build;
import android.text.Layout;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.style.AlignmentSpan;
import android.text.style.StyleSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.widget.RemoteViews;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** 1回分の表示を組み立てる。 */
final class WidgetViews {
	/** 端末の言語に合わせる。日本語以外では英語にする。 */
	private static String text(String japanese, String english) {
		return java.util.Locale.getDefault().getLanguage().equals("ja") ? japanese : english;
	}

	private static final int ROOT = android.R.id.background;
	private static final int ITEM = android.R.id.content;
	private static final int VERSION = 1;

	private final Context context;
	private final float density;

	/** 倍率と資源を読む Context を受け取る。 */
	private WidgetViews(Context context) {
		this.context = context;
		density = context.getResources().getDisplayMetrics().density;
	}

	/** 表示データから全体を作る。データがないか読めないときは、アプリの名前を表示する。 */
	static RemoteViews create(Context context, String content) {
		WidgetViews views = new WidgetViews(context);
		JSONObject root = parse(content);

		try {
			return views.root(root == null ? views.placeholder() : root);
		} catch (JSONException error) {
			throw new IllegalArgumentException(text("ウィジェットの表示データが正しくありません", "The widget display data is invalid"), error);
		}
	}

	/** 対応する版のデータだけを読む。古い版のアプリが残したデータでは失敗させない。 */
	private static JSONObject parse(String content) {
		if (content == null) {
			return null;
		}

		try {
			JSONObject data = new JSONObject(content);

			return data.optInt("version") == VERSION ? data.optJSONObject("root") : null;
		} catch (JSONException broken) {
			return null;
		}
	}

	/** アプリがまだ一度も中身を送っていないときの表示を返す。 */
	private JSONObject placeholder() throws JSONException {
		String label = context.getApplicationInfo()
				.loadLabel(context.getPackageManager()).toString();
		JSONObject text = new JSONObject()
				.put("type", "text")
				.put("text", label)
				.put("size", 16)
				.put("align", "center")
				.put("cross", "center")
				.put("color", new JSONArray().put("#FF111827").put("#FFF9FAFB"));

		return new JSONObject()
				.put("type", "column")
				.put("justify", "center")
				.put("padding", new JSONArray().put(16).put(16).put(16).put(16))
				.put("background", new JSONArray().put("#FFFFFFFF").put("#FF1F2937"))
				.put("children", new JSONArray().put(text));
	}

	/** 全体の枠に一番外側の要素を広げ、押すとアプリが開くようにする。 */
	private RemoteViews root(JSONObject content) throws JSONException {
		RemoteViews views = layout("root");

		// ホーム画面は同じ部品に続けて適用することがあるので、前回の中身を先に外す。
		views.removeAllViews(ROOT);
		content.put("grow", true).put("cross", "stretch");
		views.addView(ROOT, item(content, "column"));

		Intent launch = context.getPackageManager()
				.getLaunchIntentForPackage(context.getPackageName());

		if (launch != null) {
			views.setOnClickPendingIntent(ROOT, PendingIntent.getActivity(
					context, 0, launch,
					PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
		}

		return views;
	}

	/** 要素を1つ作る。parent は親が子を並べる向き。 */
	private RemoteViews item(JSONObject data, String parent) throws JSONException {
		String type = data.getString("type");
		String grow = data.optBoolean("grow") ? "_grow_" : "_";
		RemoteViews views = layout(type + "_" + parent + grow + data.optString("cross", "stretch"));

		frame(views, data);

		if (type.equals("text")) {
			text(views, data);
		} else {
			children(views, data, type.equals("row"));
		}

		return views;
	}

	/** 余白、背景、角丸、大きさと読み上げる名前を反映する。 */
	private void frame(RemoteViews views, JSONObject data) throws JSONException {
		JSONArray padding = data.optJSONArray("padding");
		String label = data.optString("label");

		if (padding != null) {
			views.setViewPadding(ITEM, pixels(padding.getDouble(3)), pixels(padding.getDouble(0)),
					pixels(padding.getDouble(1)), pixels(padding.getDouble(2)));
		}

		color(views, ITEM, "setBackgroundColor", data.optJSONArray("background"));

		if (!label.isEmpty()) {
			views.setContentDescription(ITEM, label);
		}

		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
			return;
		}

		if (data.has("radius")) {
			views.setViewOutlinePreferredRadius(
					ITEM, (float) data.getDouble("radius"), TypedValue.COMPLEX_UNIT_DIP);
		}

		if (data.has("width")) {
			views.setViewLayoutWidth(
					ITEM, (float) data.getDouble("width"), TypedValue.COMPLEX_UNIT_DIP);
		}

		if (data.has("height")) {
			views.setViewLayoutHeight(
					ITEM, (float) data.getDouble("height"), TypedValue.COMPLEX_UNIT_DIP);
		}
	}

	/** 文字と書式を反映する。SP で渡し、端末の文字サイズの設定に従わせる。 */
	private void text(RemoteViews views, JSONObject data) throws JSONException {
		SpannableString text = new SpannableString(data.getString("text"));
		String align = data.optString("align");
		Layout.Alignment alignment = align.equals("center") ? Layout.Alignment.ALIGN_CENTER
				: align.equals("end") ? Layout.Alignment.ALIGN_OPPOSITE : Layout.Alignment.ALIGN_NORMAL;

		// TextView の setGravity は、API 30 以前の RemoteViews では呼べない。
		text.setSpan(new AlignmentSpan.Standard(alignment), 0, text.length(),
				Spanned.SPAN_INCLUSIVE_INCLUSIVE);

		if (data.optBoolean("bold")) {
			text.setSpan(new StyleSpan(Typeface.BOLD), 0, text.length(),
					Spanned.SPAN_INCLUSIVE_INCLUSIVE);
		}

		views.setTextViewText(ITEM, text);
		views.setTextViewTextSize(
				ITEM, TypedValue.COMPLEX_UNIT_SP, (float) data.getDouble("size"));
		color(views, ITEM, "setTextColor", data.optJSONArray("color"));

		if (data.has("lines")) {
			views.setInt(ITEM, "setMaxLines", data.getInt("lines"));
		}
	}

	/** 子を順に加える。間隔は空の部品で、両端揃えは伸びる部品で空ける。 */
	private void children(RemoteViews views, JSONObject data, boolean row) throws JSONException {
		JSONArray children = data.getJSONArray("children");
		String justify = data.optString("justify", "start");
		int gap = pixels(data.optDouble("gap", 0));

		views.removeAllViews(ITEM);
		views.setInt(ITEM, "setGravity", gravity(justify, row));

		for (int i = 0; i < children.length(); i++) {
			if (i > 0 && gap > 0) {
				RemoteViews space = layout("gap");

				space.setViewPadding(ITEM, row ? gap : 0, row ? 0 : gap, 0, 0);
				views.addView(ITEM, space);
			}

			if (i > 0 && justify.equals("between")) {
				views.addView(ITEM, layout("spring"));
			}

			views.addView(ITEM, item(children.getJSONObject(i), row ? "row" : "column"));
		}
	}

	/** 並べる向きの揃え方を Android の値にする。交差する向きは各部品の配置ファイルが決める。 */
	private static int gravity(String justify, boolean row) {
		switch (justify) {
			case "center":
				return row ? Gravity.CENTER_HORIZONTAL : Gravity.CENTER_VERTICAL;
			case "end":
				return row ? Gravity.END : Gravity.BOTTOM;
			default:
				return row ? Gravity.START : Gravity.TOP;
		}
	}

	/** 明るい配色と暗い配色の色を設定する。API 30 以前では、いまの配色の色だけを渡す。 */
	private void color(RemoteViews views, int id, String method, JSONArray colors)
			throws JSONException {
		if (colors == null) {
			return;
		}

		int light = Color.parseColor(colors.getString(0));
		int dark = Color.parseColor(colors.getString(1));

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
			views.setColorInt(id, method, light, dark);
			return;
		}

		int night = context.getResources().getConfiguration().uiMode
				& Configuration.UI_MODE_NIGHT_MASK;

		views.setInt(id, method, night == Configuration.UI_MODE_NIGHT_YES ? dark : light);
	}

	/** 名前の付いた配置ファイルを開く。R クラスを作らないので、番号は名前から調べる。 */
	private RemoteViews layout(String name) {
		String owner = context.getPackageName();
		int id = context.getResources().getIdentifier("ruvo_widget_" + name, "layout", owner);

		if (id == 0) {
			throw new IllegalArgumentException(text("ウィジェットの部品がありません: ", "Missing widget part: ") + name);
		}

		return new RemoteViews(owner, id);
	}

	/** dp を物理ピクセルにする。 */
	private int pixels(double length) {
		return (int) Math.round(length * density);
	}
}
