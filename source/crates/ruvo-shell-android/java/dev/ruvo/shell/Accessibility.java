/**
 * Engine の要素を Android の仮想ビューとして公開する。
 * TalkBack のフォーカスとキーボードのフォーカスを分け、再描画後も同じ要素を追跡する。
 */
package dev.ruvo.shell;

import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.style.LocaleSpan;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewParent;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** SurfaceView の内側にあるボタン、入力欄、選択の部品、文字、画像を扱う。 */
@SuppressWarnings("deprecation")
final class Accessibility extends AccessibilityNodeProvider {
	private static final int NONE = Integer.MIN_VALUE;

	/** 標準の部品にない役割の呼び名を渡すキー。AndroidX と TalkBack が使う。 */
	private static final String ROLE_DESCRIPTION =
			"AccessibilityNodeInfo.roleDescription";

	/** アプリが用意した操作の番号の始まり。標準の操作と重ならない範囲を使う。 */
	private static final int CUSTOM_ACTION = 0x7f000000;

	private final RuvoView view;
	private final AccessibilityManager manager;
	private Map<Integer, Item> items = new LinkedHashMap<>();
	private int nextId = 1;
	private int focused = NONE;
	private int hovered = NONE;
	private String previous;
	private boolean dirty = true;

	/** 直前の更新で、支援技術に個別に知らせる要素の番号。 */
	private final List<Integer> announced = new ArrayList<>();

	/** NodeId は 64 ビットなので、プラットフォーム用には別に 32 ビットの番号を割り当てる。 */
	private static final class Item {
		final long node;
		final String role;
		final String label;
		final String value;
		final Rect bounds;
		final boolean disabled;
		final boolean focused;
		final boolean pressable;

		/** オン、オフ、一部だけオンの状態。その状態を持たなければ null。 */
		final String checked;

		/** 開いているか。開閉しない要素では null。 */
		final Boolean expanded;

		final boolean selected;
		final String description;

		/** 自動の読み上げの指定。なければ空。 */
		final String live;

		/** 値の範囲と今の値。伝えるものがなければ null。 */
		final float[] range;

		final boolean busy;
		final boolean canAdjust;

		/** 自動テストが要素を探すときの名前。なければ null。 */
		final String identifier;

		/** 読み上げる言語のタグ。端末の言語と同じなら空。 */
		final String language;

		/** アプリが用意した操作の、アプリに渡す名前と利用者に見せる名前。 */
		final List<String[]> actions = new ArrayList<>();

		/** Engine の論理ピクセルを、Android の画面上のピクセルに直す。 */
		Item(JSONObject json, float density) throws JSONException {
			node = Long.parseUnsignedLong(json.getString("id"));
			role = json.getString("role");
			label = json.getString("label");
			value = json.isNull("value") ? null : json.getString("value");
			disabled = json.getBoolean("disabled");
			focused = json.getBoolean("focused");
			pressable = json.getBoolean("pressable");
			checked = json.has("checked") ? json.getString("checked") : null;
			expanded = json.has("expanded") ? json.getBoolean("expanded") : null;
			selected = json.optBoolean("selected");
			description = json.optString("description");
			live = json.optString("live");
			range = range(json.optJSONObject("range"));

			busy = json.optBoolean("busy");
			canAdjust = json.optBoolean("adjustable");
			identifier = json.has("identifier") ? json.getString("identifier") : null;
			language = json.optString("language");
			JSONArray list = json.optJSONArray("actions");

			for (int i = 0; list != null && i < list.length(); i++) {
				JSONObject action = list.getJSONObject(i);

				actions.add(new String[] {action.getString("name"), action.getString("label")});
			}

			JSONArray box = json.getJSONArray("bounds");
			float x = (float) box.getDouble(0) * density;
			float y = (float) box.getDouble(1) * density;

			bounds = new Rect(Math.round(x), Math.round(y),
					Math.round(x + (float) box.getDouble(2) * density),
					Math.round(y + (float) box.getDouble(3) * density));
		}

		/** 今の値が分からない範囲は伝えない。 */
		private static float[] range(JSONObject json) throws JSONException {
			if (json == null || json.isNull("now")) {
				return null;
			}

			return new float[] {
				(float) json.getDouble("min"),
				(float) json.getDouble("max"),
				(float) json.getDouble("now"),
			};
		}

		/** 操作できない要素にクリックを提供しない。 */
		boolean clickable() {
			return !disabled && (pressable || role.equals("textbox"));
		}

		/** 名前や値に、読み上げる言語を付ける。指定がなければそのまま返す。 */
		CharSequence spoken(String text) {
			if (text == null || language.isEmpty()) {
				return text;
			}

			SpannableString spoken = new SpannableString(text);

			spoken.setSpan(new LocaleSpan(Locale.forLanguageTag(language)), 0, text.length(),
					Spanned.SPAN_INCLUSIVE_INCLUSIVE);
			return spoken;
		}

		/** 値を増減できるかを返す。 */
		boolean adjustable() {
			return !disabled && canAdjust;
		}

		/** 名前とは別に読み上げる今の状態を返す。なければ null。 */
		String state() {
			if (!role.equals("textbox") && value != null && !value.isEmpty()) {
				return value;
			}

			if (busy) {
				return localized("更新中", "Busy");
			}

			return "mixed".equals(checked) ? localized("一部を選択", "Partially checked") : null;
		}

		/** 標準の部品にない役割の呼び名を返す。なければ null。 */
		String roleDescription() {
			switch (role) {
				case "link": return localized("リンク", "Link");
				case "tab": return localized("タブ", "Tab");
				case "dialog": return localized("ダイアログ", "Dialog");
				case "tablist": return localized("タブの一覧", "Tab list");
				case "radiogroup": return localized("選択肢の一覧", "Radio group");
				case "list": return localized("リスト", "List");
				case "listitem": return localized("リストの項目", "List item");
				case "menu": return localized("メニュー", "Menu");
				case "menuitem": return localized("メニューの項目", "Menu item");
				case "toolbar": return localized("ツールバー", "Toolbar");
				case "search": return localized("検索", "Search");
				case "tree": return localized("階層のある一覧", "Tree");
				case "treeitem": return localized("階層のある一覧の項目", "Tree item");
				case "spinbutton": return localized("増減できる値", "Spin button");
				default: return null;
			}
		}

		/** 端末の言語に合わせる。日本語以外では英語にする。 */
		private static String localized(String japanese, String english) {
			boolean isJapanese = Locale.getDefault().getLanguage().equals("ja");

			return isJapanese ? japanese : english;
		}

		/** 前と比べて、読み上げる内容が変わったかを返す。 */
		boolean soundsDifferent(Item old) {
			return !label.equals(old.label)
					|| !description.equals(old.description)
					|| !Objects.equals(value, old.value)
					|| !Objects.equals(checked, old.checked)
					|| !Objects.equals(expanded, old.expanded)
					|| selected != old.selected
					|| busy != old.busy
					|| !Arrays.equals(range, old.range);
		}

		/** 読み上げ時に Android が識別できる、標準部品の種類を返す。 */
		String className() {
			switch (role) {
				// 階層のある一覧の部品はないので、押せる部品として伝える。
				case "treeitem":
				case "button":
					return checked == null
							? "android.widget.Button"
							: "android.widget.ToggleButton";
				case "checkbox": return "android.widget.CheckBox";
				case "radio": return "android.widget.RadioButton";
				case "switch": return "android.widget.Switch";
				case "slider": return "android.widget.SeekBar";
				case "combobox": return "android.widget.Spinner";
				case "progressbar": return "android.widget.ProgressBar";
				case "textbox": return "android.widget.EditText";
				case "img": return "android.widget.ImageView";
				case "group": return "android.view.ViewGroup";
				default: return "android.widget.TextView";
			}
		}
	}

	/** システムの支援技術の状態は問い合わせ時点で判定する。 */
	Accessibility(RuvoView view) {
		this.view = view;
		manager = view.getContext().getSystemService(AccessibilityManager.class);
	}

	/** 利用されていない間は、描画ごとの JSON 作成や JNI 呼び出しを避ける。 */
	void afterDraw() {
		dirty = true;

		if (manager != null && manager.isEnabled() && refresh()) {
			view.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);

			for (int id : announced) {
				notifyNode(id, AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
			}
		}
	}

	/** 自動の読み上げを指定した要素と、読み上げ中の要素について、内容の変化を集める。 */
	private void collectAnnounced(Map<Integer, Item> next) {
		announced.clear();

		// 最初の画面はすべてが新しいので、変化として読み上げない。
		if (items.isEmpty()) {
			return;
		}

		for (Map.Entry<Integer, Item> entry : next.entrySet()) {
			int id = entry.getKey();
			Item item = entry.getValue();
			Item old = items.get(id);

			// 編集中の文字は入力の読み上げに任せ、1文字ごとに欄全体を読み直さない。
			boolean isEditing = item.role.equals("textbox") && item.focused;
			boolean isWatched = !item.live.isEmpty() || id == focused;

			if (isWatched
					&& !isEditing
					&& (old == null || item.soundsDifferent(old))) {
				announced.add(id);
			}
		}
	}

	/** 変更があれば表示順に作り直す。削除された番号を別の操作に再利用しない。 */
	private boolean refresh() {
		if (!dirty) {
			return false;
		}

		dirty = false;
		String json = Native.semantics(view.hostId());

		if (json == null) {
			json = "[]";
		}

		if (json.equals(previous)) {
			return false;
		}

		Map<Long, Integer> ids = new HashMap<>();

		for (Map.Entry<Integer, Item> entry : items.entrySet()) {
			ids.put(entry.getValue().node, entry.getKey());
		}

		Map<Integer, Item> next = new LinkedHashMap<>();

		try {
			float density = view.getResources().getDisplayMetrics().density;
			JSONArray nodes = new JSONArray(json);

			for (int i = 0; i < nodes.length(); i++) {
				Item item = new Item(nodes.getJSONObject(i), density);

				if (item.role.equals("img") && item.label.isEmpty()) {
					continue;
				}

				Integer old = ids.get(item.node);
				int key = old != null && items.get(old).role.equals(item.role) ? old : nextId++;

				next.put(key, item);
			}
		} catch (JSONException | NumberFormatException error) {
			// 壊れたデータは読み上げず、古いボタン操作も残さない。
			next.clear();
		}

		collectAnnounced(next);
		items = next;
		previous = json;

		if (!items.containsKey(focused)) {
			focused = NONE;
		}

		if (!items.containsKey(hovered)) {
			hovered = NONE;
		}

		return true;
	}

	/** 仮想ビューの画面内の位置、読み上げ名、状態、操作の一覧を返す。 */
	@Override
	public AccessibilityNodeInfo createAccessibilityNodeInfo(int id) {
		refresh();

		if (id == HOST_VIEW_ID) {
			AccessibilityNodeInfo root = AccessibilityNodeInfo.obtain(view);

			view.onInitializeAccessibilityNodeInfo(root);

			for (int child : items.keySet()) {
				root.addChild(view, child);
			}

			return root;
		}

		Item item = items.get(id);

		if (item == null) {
			return null;
		}

		AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain(view, id);

		info.setParent(view);
		info.setPackageName(view.getContext().getPackageName());
		info.setClassName(item.className());
		info.setBoundsInParent(item.bounds);
		int[] position = new int[2];

		view.getLocationOnScreen(position);
		Rect screen = new Rect(item.bounds);

		screen.offset(position[0], position[1]);
		info.setBoundsInScreen(screen);
		info.setVisibleToUser(view.isShown() && Rect.intersects(item.bounds, new Rect(0, 0, view.getWidth(), view.getHeight())));
		info.setEnabled(!item.disabled);
		info.setFocusable(item.clickable() || item.adjustable());
		info.setFocused(item.focused);
		info.setAccessibilityFocused(id == focused);
		info.addAction(id == focused ? AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS
				: AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS);

		if (item.role.equals("textbox")) {
			info.setEditable(!item.disabled);
			info.setPassword(item.value == null);
			info.setHintText(item.label);
			info.setShowingHintText(item.value == null || item.value.isEmpty());
			info.setText(item.value);

			if (!item.disabled) {
				info.addAction(AccessibilityNodeInfo.ACTION_SET_TEXT);
			}
		} else if (item.role.equals("img")) {
			info.setContentDescription(item.spoken(item.label));
		} else {
			info.setText(item.spoken(item.label));
		}

		describe(info, item);

		if (item.clickable()) {
			info.setClickable(true);
			info.addAction(AccessibilityNodeInfo.ACTION_CLICK);
		}

		return info;
	}

	/** 役割に応じた状態、値の範囲、補足と、開閉や増減の操作を加える。 */
	private static void describe(AccessibilityNodeInfo info, Item item) {
		String state = item.state();
		String role = item.roleDescription();

		info.setSelected(item.selected);
		info.setCheckable(item.checked != null);
		info.setChecked("true".equals(item.checked));

		if (item.identifier != null) {
			info.setViewIdResourceName(item.identifier);
		}

		for (int i = 0; !item.disabled && i < item.actions.size(); i++) {
			info.addAction(new AccessibilityNodeInfo.AccessibilityAction(
					CUSTOM_ACTION + i, item.actions.get(i)[1]));
		}

		if (role != null) {
			info.getExtras().putCharSequence(ROLE_DESCRIPTION, role);
		}

		if (state != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
			info.setStateDescription(state);
		} else if (state != null) {
			info.setText(item.label + "、" + state);
		}

		if (!item.description.isEmpty()) {
			boolean named = item.role.equals("textbox") && !item.label.isEmpty();

			info.setHintText(named ? item.label + "、" + item.description : item.description);
		}

		if (item.role.equals("heading") && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
			info.setHeading(true);
		}

		if (item.live.equals("polite")) {
			info.setLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
		} else if (item.live.equals("assertive")) {
			info.setLiveRegion(View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE);
		}

		if (item.range != null) {
			info.setRangeInfo(AccessibilityNodeInfo.RangeInfo.obtain(
					AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT,
					item.range[0], item.range[1], item.range[2]));
		}

		if (item.adjustable()) {
			info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
			info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
		}

		if (item.expanded != null && item.clickable()) {
			info.addAction(item.expanded
					? AccessibilityNodeInfo.ACTION_COLLAPSE
					: AccessibilityNodeInfo.ACTION_EXPAND);
		}
	}

	/** 今の状態から変わる向きの開閉だけを受け付ける。 */
	private static boolean toggles(Item item, int action) {
		if (item.expanded == null) {
			return false;
		}

		return action == (item.expanded
				? AccessibilityNodeInfo.ACTION_COLLAPSE
				: AccessibilityNodeInfo.ACTION_EXPAND);
	}

	/** 読み上げ用と入力用のフォーカスは別々に返す。 */
	@Override
	public AccessibilityNodeInfo findFocus(int focus) {
		refresh();

		if (focus == AccessibilityNodeInfo.FOCUS_ACCESSIBILITY) {
			return createAccessibilityNodeInfo(focused);
		}

		for (Map.Entry<Integer, Item> entry : items.entrySet()) {
			if (entry.getValue().focused) {
				return createAccessibilityNodeInfo(entry.getKey());
			}
		}

		return null;
	}

	/** フォーカス変更またはクリックを処理し、必要な入力欄の更新を同じスレッドで行う。 */
	@Override
	public boolean performAction(int id, int action, Bundle arguments) {
		if (id == HOST_VIEW_ID) {
			return view.performAccessibilityAction(action, arguments);
		}

		refresh();
		Item item = items.get(id);

		if (item == null) {
			return false;
		}

		if (action == AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS && id != focused) {
			notifyNode(focused, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED);
			focused = id;
			notifyNode(id, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED);
			return true;
		}

		if (action == AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS && id == focused) {
			focused = NONE;
			notifyNode(id, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED);
			return true;
		}

		long host = view.hostId();
		boolean forward = action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD;

		if (item.adjustable()
				&& (forward || action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)) {
			boolean adjusted = Native.adjust(host, item.node, forward);

			view.flush();
			return adjusted;
		}

		int custom = action - CUSTOM_ACTION;

		if (!item.disabled && custom >= 0 && custom < item.actions.size()) {
			boolean handled = Native.accessibilityAction(host, item.node, item.actions.get(custom)[0]);

			view.flush();
			return handled;
		}

		if (!item.clickable()) {
			return false;
		}

		if (toggles(item, action)) {
			boolean opened = Native.expand(host, item.node,
					action == AccessibilityNodeInfo.ACTION_EXPAND);

			view.flush();
			return opened;
		}

		if (action == AccessibilityNodeInfo.ACTION_CLICK) {
			if (!Native.activate(host, item.node)) {
				return false;
			}

			view.flush();
			notifyNode(id, AccessibilityEvent.TYPE_VIEW_CLICKED);
			return true;
		}

		if (action == AccessibilityNodeInfo.ACTION_SET_TEXT && item.role.equals("textbox") && arguments != null) {
			CharSequence text = arguments.getCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE);

			if (text == null || !Native.startEditing(host, item.node)) {
				return false;
			}

			Native.edit(host, Native.SELECT_ALL);
			Native.commitText(host, text.toString(), 1);
			view.flush();
			return true;
		}

		return false;
	}

	/** 段落の中のリンクは段落と同じ枠を持つので、段落を触れて読めるように残しているかを返す。 */
	private static boolean isInline(Item item, Item behind) {
		return behind != null
				&& item.role.equals("link")
				&& (behind.role.equals("text") || behind.role.equals("heading"))
				&& behind.bounds.equals(item.bounds);
	}

	/** タッチ探索では、最後に描いた手前の要素を優先して通知する。中のリンクへは左右の移動で進む。 */
	boolean explore(MotionEvent event) {
		if (manager == null || !manager.isTouchExplorationEnabled()) {
			return false;
		}

		refresh();
		int next = NONE;

		if (event.getActionMasked() != MotionEvent.ACTION_HOVER_EXIT) {
			for (Map.Entry<Integer, Item> entry : items.entrySet()) {
				Item item = entry.getValue();

				if (item.bounds.contains((int) event.getX(), (int) event.getY())
						&& !isInline(item, items.get(next))) {
					next = entry.getKey();
				}
			}
		}

		if (next != hovered) {
			notifyNode(next, AccessibilityEvent.TYPE_VIEW_HOVER_ENTER);
			notifyNode(hovered, AccessibilityEvent.TYPE_VIEW_HOVER_EXIT);
			hovered = next;
		}

		return true;
	}

	/** 文字と状態のどちらが変わっても読み直される種類を返す。 */
	private static int contentChanges() {
		int types = AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT;

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
			types |= AccessibilityEvent.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION;
		}

		return types;
	}

	/** 変化した要素を親に知らせる。入力値は通知に含めない。 */
	private void notifyNode(int id, int type) {
		Item item = items.get(id);
		ViewParent parent = view.getParent();

		if (item == null || manager == null || !manager.isEnabled() || parent == null) {
			return;
		}

		AccessibilityEvent event = AccessibilityEvent.obtain(type);

		event.setSource(view, id);
		event.setClassName(item.className());
		event.setPackageName(view.getContext().getPackageName());
		event.setEnabled(!item.disabled);
		event.setChecked("true".equals(item.checked));

		if (type == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED) {
			event.setContentChangeTypes(contentChanges());
		}

		event.setContentDescription(item.label);
		parent.requestSendAccessibilityEvent(view, event);
	}
}
