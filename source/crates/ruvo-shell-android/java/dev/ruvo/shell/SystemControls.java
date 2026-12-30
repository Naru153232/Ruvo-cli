/**
 * スイッチや進行状況などを、Android の部品で表示する。
 *
 * 主な機能
 * - 要素ごとの部品の作成、移動、取り外し
 * - 値と色の反映と、操作の通知
 *
 * 値はアプリが持つ。部品が動いたら Engine に知らせ、次の一覧で届いた値に合わせ直す。
 * 読み上げは描画面が受け持つので、部品自身は受けない。キーボードの入力先も描画面だが、文字の入力欄に
 * 触れている間だけは、その部品に移る。
 */
package dev.ruvo.shell;

import android.R;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.content.res.TypedArray;
import android.os.Build;
import android.view.ContextThemeWrapper;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.widget.CheckBox;
import android.widget.CompoundButton;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ProgressBar;
import android.widget.RadioButton;
import android.widget.SeekBar;
import android.widget.Switch;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** 要素の番号ごとに、切り抜きの枠と部品を一組持つ。 */
final class SystemControls {
	/** 割合を表す整数の最大値。 */
	private static final int SCALE = 10000;

	/** 一つの表示。 */
	private final class Entry {
		final long node;
		final String kind;
		/** 種類と、作り直さないと変えられない見せ方。 */
		final String style;
		final FrameLayout clip;
		final View widget;
		/** 値の形が単純な割合ではない部品。ほかは null。 */
		final ControlPart part;
		/** 値を反映している間は、変化を利用者の操作とみなさない。 */
		boolean applying;
		/** スライダーをつかんでいる間は、届いた値で引き戻さない。 */
		boolean sliding;
		/** 一度でも値を反映したか。最初は動きを付けない。 */
		boolean shown;
		/** 最後に反映した色。 */
		String colors;

		Entry(long node, String kind, JSONObject item) {
			this.node = node;
			this.kind = kind;
			style = style(item);
			clip = new FrameLayout(view.getContext());
			part = ControlPart.create(themed, kind, item, new ControlPart.Report() {
				@Override
				public void moved(int phase, float value) {
					view.controlMoved(node, phase, value);
				}

				@Override
				public void typed(String text) {
					view.controlTyped(node, text);
				}
			});
			widget = part == null ? create(themed, kind) : part.widget;
			clip.setClipChildren(true);

			if (part == null || !part.types()) {
				widget.setFocusable(false);
				widget.setFocusableInTouchMode(false);
			}

			clip.addView(widget);

			if (part == null) {
				listen();
			}
		}

		/** 操作を Engine に知らせる。 */
		private void listen() {
			if (widget instanceof CompoundButton) {
				((CompoundButton) widget).setOnCheckedChangeListener((button, checked) -> {
					if (!applying) {
						view.controlMoved(node, Native.CONTROL_CHANGE, checked ? 1 : 0);
					}
				});
			} else if (widget instanceof SeekBar) {
				((SeekBar) widget).setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
					@Override
					public void onProgressChanged(SeekBar bar, int progress, boolean fromUser) {
						if (fromUser) {
							view.controlMoved(
									node, Native.CONTROL_CHANGE, (float) progress / SCALE);
						}
					}

					@Override
					public void onStartTrackingTouch(SeekBar bar) {
						sliding = true;
						view.controlMoved(node, Native.CONTROL_START, 0);
					}

					@Override
					public void onStopTrackingTouch(SeekBar bar) {
						if (sliding) {
							sliding = false;
							view.controlMoved(node, Native.CONTROL_END, 0);
						}
					}
				});
			}
		}

		/** 値と見た目を合わせる。 */
		void update(JSONObject item) {
			boolean disabled = item.optBoolean("disabled");
			boolean endless = item.isNull("value");
			double value = item.optDouble("value", 0);

			applying = true;
			enable(widget, !disabled);

			if (disabled && sliding) {
				// 使えなくなった SeekBar は、指を離したことを知らせない。反映の途中なので後で伝える。
				sliding = false;
				view.post(() -> view.controlMoved(node, Native.CONTROL_END, 0));
			}

			// 使えない部品は Android が薄く描くので、Ruvo の薄さを重ねない。
			clip.setAlpha(disabled ? 1 : (float) item.optDouble("opacity", 1));
			recolor(item);

			if (part != null) {
				part.update(item);
			} else if (widget instanceof CompoundButton) {
				CompoundButton button = (CompoundButton) widget;

				if (button.isChecked() != value >= 0.5) {
					button.setChecked(value >= 0.5);
				}
			} else if (kind.equals("slider") || kind.equals("progress")) {
				ProgressBar bar = (ProgressBar) widget;
				int progress = (int) Math.round(value * SCALE);

				if (bar.isIndeterminate() != endless) {
					bar.setIndeterminate(endless);
				}

				if (!sliding && bar.getProgress() != progress) {
					bar.setProgress(progress, shown);
				}
			}

			if (!shown) {
				// 作った直後の値の反映には、動きを付けない。
				widget.jumpDrawablesToCurrentState();
				shown = true;
			}

			applying = false;
		}

		/** 指定された色に替える。指定が消えたら、テーマの色に戻す。 */
		private void recolor(JSONObject item) {
			String latest = item.optString("tint") + "," + item.optString("track") + ","
					+ item.optString("thumb");

			if (latest.equals(colors) || (colors == null && latest.equals(",,"))) {
				return;
			}

			colors = latest;

			ColorStateList tint = color(item, "tint");
			ColorStateList track = color(item, "track");
			ColorStateList thumb = color(item, "thumb");

			if (part != null) {
				part.recolor(tint, track);
			} else if (widget instanceof Switch) {
				((Switch) widget).setTrackTintList(states(tint, track));
				((Switch) widget).setThumbTintList(thumb);
			} else if (widget instanceof CompoundButton) {
				((CompoundButton) widget).setButtonTintList(states(tint, null));
			} else if (kind.equals("spinner")) {
				((ProgressBar) widget).setIndeterminateTintList(tint);
			} else {
				((ProgressBar) widget).setProgressTintList(tint);
				((ProgressBar) widget).setIndeterminateTintList(tint);
				((ProgressBar) widget).setProgressBackgroundTintList(track);

				if (widget instanceof SeekBar) {
					((SeekBar) widget).setThumbTintList(thumb == null ? tint : thumb);
				}
			}
		}

		/** 切り抜きの枠と部品を、画素の位置に置く。位置だけの変化では配置をやり直さない。 */
		void place(JSONArray frame, JSONArray area, boolean visible) {
			float density = view.getResources().getDisplayMetrics().density;

			clip.setVisibility(visible ? View.VISIBLE : View.INVISIBLE);
			clip.setTranslationX(px(area.optDouble(0), density));
			clip.setTranslationY(px(area.optDouble(1), density));
			widget.setTranslationX(px(frame.optDouble(0) - area.optDouble(0), density));
			widget.setTranslationY(px(frame.optDouble(1) - area.optDouble(1), density));
			resize(clip, px(area.optDouble(2), density), px(area.optDouble(3), density));

			int width = px(frame.optDouble(2), density);
			int height = px(frame.optDouble(3), density);

			if (part != null && part.scales()) {
				fit(width, height);
			} else {
				resize(widget, width, height);
			}
		}

		/** 標準の大きさで配置し、枠に入らないときだけ縮めて、中央に置く。 */
		private void fit(int width, int height) {
			widget.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED);

			int wide = Math.max(widget.getMeasuredWidth(), 1);
			int high = Math.max(widget.getMeasuredHeight(), 1);
			float scale = Math.min(1, Math.min((float) width / wide, (float) height / high));

			resize(widget, wide, high);
			widget.setPivotX(0);
			widget.setPivotY(0);
			widget.setScaleX(scale);
			widget.setScaleY(scale);
			widget.setTranslationX(widget.getTranslationX() + (width - wide * scale) / 2);
			widget.setTranslationY(widget.getTranslationY() + (height - high * scale) / 2);
		}
	}

	/** 前に測った標準の大きさ。作った時点で、OS が別のスレッドで読み始める。 */
	private final SharedPreferences measured;
	private final RuvoView view;
	private final Map<Long, Entry> entries = new HashMap<>();
	/** すべての部品を入れる層。描画面のすぐ上に置く。 */
	private ControlLayer layer;
	/** 部品のテーマ。端末の配色が変わったら作り直す。 */
	private Context themed;
	private boolean dark;
	/** 描いた後に反映する一覧。 */
	private String waiting;
	/** 文字の入力を受けていると Engine に伝えた部品。なければ null。 */
	private Long typing;
	/** 入力先が変わったら確かめる。この通知は配置や Engine の処理の途中にも届くので、後で行う。 */
	private final ViewTreeObserver.OnGlobalFocusChangeListener focus =
			(old, latest) -> checkLater();
	private final Runnable check = this::checkTyping;

	SystemControls(RuvoView view) {
		this.view = view;
		measured = view.getContext().getSharedPreferences("ruvo.controls", Context.MODE_PRIVATE);
		themed = theme();
	}

	/** 端末の配色に合うテーマを作る。 */
	private Context theme() {
		int night = view.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;

		dark = night == Configuration.UI_MODE_NIGHT_YES;
		return new ContextThemeWrapper(view.getContext(), dark
				? R.style.Theme_DeviceDefault_NoActionBar
				: R.style.Theme_DeviceDefault_Light_NoActionBar);
	}

	/** 部品を作る。 */
	private static View create(Context context, String kind) {
		switch (kind) {
			case "switch": return new Switch(context);
			case "checkbox": return new CheckBox(context);
			case "radio": return new RadioButton(context);
			case "slider": {
				SeekBar bar = new SeekBar(context);

				bar.setMax(SCALE);
				return bar;
			}
			case "progress": {
				ProgressBar bar =
						new ProgressBar(context, null, R.attr.progressBarStyleHorizontal);

				bar.setMax(SCALE);
				return bar;
			}
			default: return new ProgressBar(context);
		}
	}

	/**
	 * switch、checkbox、radio、slider、progress の順に、標準の幅と高さを論理ピクセルで並べた JSON。
	 *
	 * 部品を作って測ると起動が遅くなるので、OS の版と表示の設定が同じ間は、前に測った値を使う。
	 */
	String sizes() {
		float density = view.getResources().getDisplayMetrics().density;
		String key = Build.FINGERPRINT + " " + density + " "
				+ view.getResources().getConfiguration().fontScale + " "
				+ view.getContext().getApplicationInfo().targetSdkVersion;
		String saved = key.equals(measured.getString("key", null))
				? measured.getString("sizes", null) : null;

		if (saved != null) {
			return saved;
		}

		String sizes = measure(density);

		measured.edit().putString("key", key).putString("sizes", sizes).apply();
		return sizes;
	}

	/** 部品を一つずつ作って測る。 */
	private String measure(float density) {
		JSONArray sizes = new JSONArray();

		for (String kind : new String[] {"switch", "checkbox", "radio", "slider", "progress"}) {
			View sample = create(themed, kind);

			sample.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED);
			sizes.put(Math.round(sample.getMeasuredWidth() / density));
			sizes.put(Math.round(sample.getMeasuredHeight() / density));
		}

		return sizes.toString();
	}

	/** 一覧を預かる。Engine の処理中なので、まだ View には触れない。 */
	void set(String json) {
		waiting = json;
	}

	/** 預かった一覧を反映する。描画と同じ画面更新に間に合うよう、描いた直後に呼ぶ。 */
	void apply() {
		if (waiting == null || !(view.getParent() instanceof ViewGroup)) {
			return;
		}

		String json = waiting;

		waiting = null;

		try {
			update(new JSONArray(json));
		} catch (JSONException broken) {
			throw new IllegalStateException(broken);
		}
	}

	/** 一覧に合わせて部品を作り、動かし、外す。 */
	private void update(JSONArray items) throws JSONException {
		int night = view.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
		Set<Long> seen = new HashSet<>();

		if (dark != (night == Configuration.UI_MODE_NIGHT_YES)) {
			close();
			themed = theme();
		}

		if (items.length() > 0 && layer == null) {
			ViewGroup parent = (ViewGroup) view.getParent();

			layer = new ControlLayer(view);
			layer.setImportantForAccessibility(
					View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
			parent.addView(layer, parent.indexOfChild(view) + 1, new FrameLayout.LayoutParams(
					ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
			layer.getViewTreeObserver().addOnGlobalFocusChangeListener(focus);
		}

		for (int at = 0; at < items.length(); at++) {
			JSONObject item = items.getJSONObject(at);
			long node = item.getLong("node");
			String kind = item.getString("kind");
			Entry entry = entries.get(node);

			if (entry != null && !entry.style.equals(style(item))) {
				remove(entry);
				entry = null;
			}

			if (entry == null) {
				entry = new Entry(node, kind, item);
				entries.put(node, entry);
				layer.addView(entry.clip);
			}

			seen.add(node);
			entry.update(item);
			entry.place(item.getJSONArray("frame"), item.getJSONArray("clip"),
					item.getBoolean("visible"));
		}

		entries.values().removeIf((entry) -> {
			if (seen.contains(entry.node)) {
				return false;
			}

			remove(entry);
			return true;
		});
	}

	/** 作り直すかを決める文字。 */
	private static String style(JSONObject item) {
		return item.optString("kind") + ":" + item.optString("variant") + ":" + item.optInt("step", 1);
	}

	/** 中の部品も一緒に、使えるかを変える。 */
	private static void enable(View target, boolean enabled) {
		if (target.isEnabled() != enabled) {
			target.setEnabled(enabled);
		}

		if (target instanceof ViewGroup) {
			ViewGroup group = (ViewGroup) target;

			for (int at = 0; at < group.getChildCount(); at++) {
				enable(group.getChildAt(at), enabled);
			}
		}
	}

	/** 部品を外す。文字を入力していたら、入力先を描画面に戻す。 */
	private void remove(Entry entry) {
		boolean focused = entry.clip.hasFocus();

		layer.removeView(entry.clip);

		if (focused) {
			view.requestFocus();
			checkLater();
		}
	}

	/** 文字の入力を受けている部品の番号。なければ null。 */
	private Long typingNode() {
		View focused = layer == null ? null : layer.findFocus();

		if (!(focused instanceof EditText)) {
			return null;
		}

		for (Entry entry : entries.values()) {
			if (entry.clip.hasFocus()) {
				return entry.node;
			}
		}

		return null;
	}

	/** 部品が文字の入力を受けているかを返す。 */
	boolean isTyping() {
		return typingNode() != null;
	}

	/** 入力先が落ち着いた後に、一度だけ確かめる。 */
	private void checkLater() {
		view.removeCallbacks(check);
		view.post(check);
	}

	/** 文字の入力を受ける部品が、前に伝えたときから変わっていれば伝える。 */
	private void checkTyping() {
		Long latest = typingNode();
		Long last = typing;

		if (Objects.equals(last, latest)) {
			return;
		}

		// 伝えている間にも入力先が変わることがあるので、先に覚える。
		typing = latest;

		if (latest != null) {
			view.controlFocused(latest, true);
		}

		if (last != null) {
			view.controlFocused(last, false);
		}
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

	/** 指定された色。なければ null。 */
	private static ColorStateList color(JSONObject item, String name) {
		return item.isNull(name) ? null : ColorStateList.valueOf((int) item.optLong(name));
	}

	/** 入っているときと切れているときの色。どちらも指定がなければ null で、テーマの色になる。 */
	private ColorStateList states(ColorStateList on, ColorStateList off) {
		if (on == null && off == null) {
			return null;
		}

		return new ColorStateList(new int[][] {{R.attr.state_checked}, {}}, new int[] {
			on == null ? themeColor(R.attr.colorAccent) : on.getDefaultColor(),
			off == null ? themeColor(R.attr.colorControlNormal) : off.getDefaultColor(),
		});
	}

	/** テーマの色を読む。 */
	private int themeColor(int attribute) {
		TypedArray values = themed.obtainStyledAttributes(new int[] {attribute});

		try {
			return values.getColor(0, 0xFF888888);
		} finally {
			values.recycle();
		}
	}

	/** すべて外す。 */
	void close() {
		boolean typed = isTyping();

		entries.clear();

		if (layer != null) {
			layer.getViewTreeObserver().removeOnGlobalFocusChangeListener(focus);
		}

		if (layer != null && layer.getParent() instanceof ViewGroup) {
			((ViewGroup) layer.getParent()).removeView(layer);
		}

		layer = null;

		if (typed) {
			view.requestFocus();
			checkLater();
		}
	}
}
