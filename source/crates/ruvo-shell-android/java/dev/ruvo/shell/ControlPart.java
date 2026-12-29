/**
 * 値の形が単純な割合ではない操作部品。
 *
 * 主な機能
 * - 回す選択、候補のメニュー、日付と時刻、ボタン、星、入力欄の作成
 * - 届いた値の反映と、操作の通知
 *
 * 置き場所と切り抜きは SystemControls が受け持つ。
 */
package dev.ruvo.shell;

import android.R;
import android.content.Context;
import android.content.res.ColorStateList;
import android.text.Editable;
import android.text.InputType;
import android.text.Spannable;
import android.text.SpanWatcher;
import android.text.Spanned;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.AutoCompleteTextView;
import android.widget.Button;
import android.widget.DatePicker;
import android.widget.LinearLayout;
import android.widget.NumberPicker;
import android.widget.RatingBar;
import android.widget.SearchView;
import android.widget.Spinner;
import android.widget.TextView;
import android.widget.TimePicker;
import java.util.Calendar;
import java.util.Locale;
import org.json.JSONArray;
import org.json.JSONObject;

/** 部品の一つ。 */
abstract class ControlPart {
	/** 操作の通知先。 */
	interface Report {
		void moved(int phase, float value);

		void typed(String text);
	}

	/** 画面に置く部品。 */
	final View widget;
	final Report report;
	/** 値を反映している間は、変化を利用者の操作とみなさない。 */
	boolean applying;

	ControlPart(View widget, Report report) {
		this.widget = widget;
		this.report = report;
	}

	/** 値を合わせる。`applying` が真の間に呼ばれる。 */
	abstract void apply(JSONObject item);

	/** 値を合わせ、その間の変化は知らせない。 */
	final void update(JSONObject item) {
		applying = true;

		try {
			apply(item);
		} finally {
			applying = false;
		}
	}

	/** 色を変えられる部品は、色を合わせる。null なら標準の色に戻す。 */
	void recolor(ColorStateList tint, ColorStateList track) {}

	/** 標準の大きさで作り、枠に入るように縮めるか。偽なら、枠の大きさに合わせて配置する。 */
	boolean scales() {
		return false;
	}

	/** 部品が自分で文字の入力を受けるか。 */
	boolean types() {
		return false;
	}

	/** 部品を作る。知らない種類なら null。 */
	static ControlPart create(Context context, String kind, JSONObject item, Report report) {
		String variant = item.optString("variant");

		switch (kind) {
			case "wheel": return new Wheel(context, report);
			case "select": return new Choice(context, report);
			case "button": return new Press(context, variant, report);
			case "rating": return new Stars(context, report);
			case "combo": return new Field(new AutoCompleteTextView(context), null, report);
			case "search": {
				SearchView search = new SearchView(context);

				search.setIconifiedByDefault(false);
				return new Field(field(search), search, report);
			}
			case "date":
			case "time":
			case "datetime":
				return new Moment(context, kind, variant.equals("wheel"),
						Math.max(item.optInt("step", 1), 1), report);
			default: return null;
		}
	}

	/** 検索欄の中の入力欄を探す。 */
	private static AutoCompleteTextView field(View view) {
		if (view instanceof AutoCompleteTextView) {
			return (AutoCompleteTextView) view;
		}

		if (view instanceof ViewGroup) {
			ViewGroup group = (ViewGroup) view;

			for (int at = 0; at < group.getChildCount(); at++) {
				AutoCompleteTextView found = field(group.getChildAt(at));

				if (found != null) {
					return found;
				}
			}
		}

		return null;
	}

	/** 候補の文字。 */
	private static String[] labels(JSONObject item) {
		JSONArray items = item.optJSONArray("items");
		String[] labels = new String[items == null ? 0 : items.length()];

		for (int at = 0; at < labels.length; at++) {
			labels[at] = items.optString(at);
		}

		return labels;
	}

	/** 縦に回して選ぶ。 */
	private static final class Wheel extends ControlPart {
		private final NumberPicker wheel;
		private String items = "";

		Wheel(Context context, Report report) {
			super(TimeWheels.wheel(context, 0, 0), report);
			wheel = (NumberPicker) widget;
			wheel.setOnValueChangedListener((picker, old, latest) -> {
				if (!applying) {
					report.moved(Native.CONTROL_CHANGE, latest);
				}
			});
		}

		@Override
		void apply(JSONObject item) {
			String latest = item.optString("items");
			int value = (int) item.optDouble("value", 0);

			if (!latest.equals(items)) {
				String[] labels = labels(item);

				items = latest;
				// 文字の数が範囲より少ないと例外になるので、一度外してから範囲を変える。
				wheel.setDisplayedValues(null);
				wheel.setMaxValue(Math.max(labels.length - 1, 0));
				wheel.setDisplayedValues(labels.length == 0 ? null : labels);
				wheel.setWrapSelectorWheel(false);
			}

			if (wheel.getValue() != value) {
				wheel.setValue(value);
			}
		}
	}

	/** 押すと候補の一覧を開く。値がない間は、先頭に案内の文字を足す。 */
	private static final class Choice extends ControlPart {
		private final Spinner spinner;
		private String items = "";
		/** 先頭に足した案内の数。 */
		private int extra;
		private int known;

		Choice(Context context, Report report) {
			super(new Spinner(context), report);
			spinner = (Spinner) widget;
			spinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
				/** 配置の後に遅れて届くので、覚えた番号と違うときだけ利用者の操作とみなす。 */
				@Override
				public void onItemSelected(AdapterView<?> parent, View row, int at, long id) {
					if (at != known) {
						known = at;

						if (at >= extra) {
							report.moved(Native.CONTROL_CHANGE, at - extra);
						}
					}
				}

				@Override
				public void onNothingSelected(AdapterView<?> parent) {}
			});
		}

		@Override
		void apply(JSONObject item) {
			boolean empty = item.isNull("value");
			String latest = empty + item.optString("placeholder") + item.optString("items");

			if (!latest.equals(items)) {
				ArrayAdapter<String> rows = new ArrayAdapter<>(
						spinner.getContext(), R.layout.simple_spinner_item);

				items = latest;
				extra = empty ? 1 : 0;

				if (empty) {
					rows.add(item.optString("placeholder"));
				}

				rows.addAll(labels(item));
				rows.setDropDownViewResource(R.layout.simple_spinner_dropdown_item);
				spinner.setAdapter(rows);
				known = 0;
			}

			int value = empty ? 0 : (int) item.optDouble("value");

			if (value >= 0 && value < spinner.getCount()) {
				known = value;

				if (spinner.getSelectedItemPosition() != value) {
					spinner.setSelection(value, false);
				}
			}
		}
	}

	/** ボタン。 */
	private static final class Press extends ControlPart {
		private final Button button;
		private final boolean prominent;
		private final ColorStateList standard;

		Press(Context context, String variant, Report report) {
			super(create(context, variant), report);
			button = (Button) widget;
			prominent = variant.equals("prominent");
			standard = button.getTextColors();
			button.setAllCaps(false);
			button.setOnClickListener((view) -> report.moved(Native.CONTROL_CHANGE, 1));
		}

		/** 見せ方に合う標準のスタイルで作る。 */
		private static Button create(Context context, String variant) {
			switch (variant) {
				case "prominent":
					return new Button(context, null, 0, R.style.Widget_DeviceDefault_Button_Colored);
				case "bordered":
					return new Button(context);
				default:
					return new Button(
							context, null, 0, R.style.Widget_DeviceDefault_Button_Borderless_Colored);
			}
		}

		@Override
		void apply(JSONObject item) {
			String[] labels = labels(item);
			String label = labels.length == 0 ? "" : labels[0];

			if (!label.contentEquals(button.getText())) {
				button.setText(label);
			}
		}

		@Override
		void recolor(ColorStateList tint, ColorStateList track) {
			if (prominent) {
				button.setBackgroundTintList(tint);
			} else {
				button.setTextColor(tint == null ? standard : tint);
			}
		}
	}

	/** 星の評価。 */
	private static final class Stars extends ControlPart {
		private final RatingBar stars;

		Stars(Context context, Report report) {
			super(new RatingBar(context), report);
			stars = (RatingBar) widget;
			stars.setOnRatingBarChangeListener((bar, rating, fromUser) -> {
				if (fromUser && !applying) {
					float whole = (float) Math.ceil(rating);

					// 端数のある評価を見せている間も、選べるのは星一つずつにする。
					applying = true;
					bar.setRating(whole);
					applying = false;
					report.moved(Native.CONTROL_CHANGE, whole);
				}
			});
		}

		@Override
		void apply(JSONObject item) {
			int count = Math.max(labels(item).length, 1);
			float value = (float) item.optDouble("value", 0);
			float step = value == Math.rint(value) ? 1 : 0.1f;

			if (stars.getNumStars() != count) {
				stars.setNumStars(count);
			}

			if (stars.getStepSize() != step) {
				stars.setStepSize(step);
			}

			if (stars.getRating() != value) {
				stars.setRating(value);
			}
		}

		@Override
		void recolor(ColorStateList tint, ColorStateList track) {
			stars.setProgressTintList(tint);
			stars.setProgressBackgroundTintList(track);
		}

		@Override
		boolean scales() {
			return true;
		}
	}

	/** 日付、時刻、その両方。暦と時計か、回す部品で見せる。 */
	private static final class Moment extends ControlPart {
		/** 範囲の指定がないときの、選べる最初と最後の日。 */
		private static final String FIRST = "1900-01-01";
		private static final String LAST = "2100-12-31";

		private DatePicker day;
		private TimePicker clock;
		private TimeWheels wheels;
		private String min = "";
		private String max = "";

		Moment(Context context, String kind, boolean wheel, int step, Report report) {
			super(new LinearLayout(context), report);

			LinearLayout column = (LinearLayout) widget;

			column.setOrientation(LinearLayout.VERTICAL);
			column.setGravity(Gravity.CENTER_HORIZONTAL);

			if (!kind.equals("time")) {
				day = wheel ? new DatePicker(context, null, 0, R.style.Widget_DatePicker)
						: new DatePicker(context);
				day.setOnDateChangedListener((picker, year, month, date) -> changed());
				// 数の打ち込みを受けると、キーボードが描画面から離れる。
				day.setDescendantFocusability(ViewGroup.FOCUS_BLOCK_DESCENDANTS);
				column.addView(day, wrap());
			}

			// 時計の画面は刻みを選べず、暦と並べると高すぎるので、そのときは回す部品にする。
			if (kind.equals("time") && !wheel && step == 1) {
				clock = new TimePicker(context);
				clock.setIs24HourView(android.text.format.DateFormat.is24HourFormat(context));
				clock.setOnTimeChangedListener((picker, hour, minute) -> changed());
				column.addView(clock, wrap());
			} else if (!kind.equals("date")) {
				wheels = new TimeWheels(context, Math.min(step, 59));
				wheels.onChange(this::changed);
				column.addView(wheels, wrap());
			}
		}

		private static LinearLayout.LayoutParams wrap() {
			return new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT,
					ViewGroup.LayoutParams.WRAP_CONTENT);
		}

		/** 選んだ値を、範囲に収めて知らせる。どの形も、文字の順が時の順になる。 */
		private void changed() {
			if (applying) {
				return;
			}

			String text = text();

			if (!min.isEmpty() && text.compareTo(min) < 0) {
				text = min;
			} else if (!max.isEmpty() && text.compareTo(max) > 0) {
				text = max;
			}

			report.typed(text);
		}

		/** 今の部品の値。 */
		private String text() {
			String date = day == null ? null : String.format(Locale.ROOT, "%04d-%02d-%02d",
					day.getYear(), day.getMonth() + 1, day.getDayOfMonth());
			String time = clock != null
					? String.format(Locale.ROOT, "%02d:%02d", clock.getHour(), clock.getMinute())
					: wheels != null ? wheels.time() : null;

			return date == null ? time : time == null ? date : date + "T" + time;
		}

		/** 日付の部分を、端末の時差の正午にする。 */
		private static long noon(String text) {
			Calendar noon = Calendar.getInstance();

			noon.clear();
			noon.set(number(text, 0, 4), number(text, 5, 7) - 1, number(text, 8, 10), 12, 0);
			return noon.getTimeInMillis();
		}

		private static int number(String text, int from, int to) {
			return Integer.parseInt(text.substring(from, to));
		}

		/** 値の文字の形が正しいか。日付と時刻の長さも合わせる。 */
		private boolean reads(String text) {
			String pattern = day == null ? "\\d\\d:\\d\\d"
					: wheels == null ? "\\d{4}-\\d\\d-\\d\\d" : "\\d{4}-\\d\\d-\\d\\dT\\d\\d:\\d\\d";

			return text.matches(pattern);
		}

		@Override
		void apply(JSONObject item) {
			String text = item.optString("text");
			String low = reads(item.optString("min")) ? item.optString("min") : "";
			String high = reads(item.optString("max")) ? item.optString("max") : "";

			if (day != null && (!low.equals(min) || !high.equals(max))) {
				// 途中で範囲が逆にならないよう、最後の日を一度広げる。
				day.setMaxDate(noon(LAST));
				day.setMinDate(noon(low.isEmpty() ? FIRST : low));
				day.setMaxDate(noon(high.isEmpty() ? LAST : high));
			}

			min = low;
			max = high;

			if (!reads(text) || text.equals(text())) {
				return;
			}

			if (day != null) {
				day.updateDate(number(text, 0, 4), number(text, 5, 7) - 1, number(text, 8, 10));
			}

			int time = text.length() - 5;

			if (clock != null) {
				clock.setHour(number(text, time, time + 2));
				clock.setMinute(number(text, time + 3, time + 5));
			} else if (wheels != null) {
				wheels.set(number(text, time, time + 2), number(text, time + 3, time + 5));
			}
		}

		@Override
		boolean scales() {
			return true;
		}
	}

	/** 候補の付いた入力欄と、検索欄。 */
	private static final class Field extends ControlPart implements TextWatcher, SpanWatcher {
		/** これより前の文字は、変換せずに打つ言語の文字とみなす。 */
		private static final char CONVERTED = 0x2E80;

		private final AutoCompleteTextView field;
		private final SearchView search;
		private final Runnable send = this::send;
		private String items = "[]";
		/** アプリと最後に合わせた文字。 */
		private String known = "";

		Field(AutoCompleteTextView field, SearchView search, Report report) {
			super(search == null ? field : search, report);
			this.field = field;
			this.search = search;
			field.setSingleLine(true);
			field.setInputType(InputType.TYPE_CLASS_TEXT);
			field.setThreshold(1);
			field.addTextChangedListener(this);
			watch();
			field.setOnEditorActionListener((view, action, event) -> {
				// 物理キーボードでは、押したときと離したときの両方で届くことがある。
				if (event != null && event.getAction() != android.view.KeyEvent.ACTION_DOWN) {
					return true;
				}

				field.removeCallbacks(send);
				send();
				report.moved(Native.CONTROL_END, 0);
				hideKeyboard(view);
				return true;
			});

			if (search == null) {
				field.setImeOptions(EditorInfo.IME_ACTION_DONE);
			} else {
				field.setImeOptions(EditorInfo.IME_ACTION_SEARCH);
				search.clearFocus();
			}
		}

		private static void hideKeyboard(TextView view) {
			view.getContext().getSystemService(InputMethodManager.class)
					.hideSoftInputFromWindow(view.getWindowToken(), 0);
		}

		/** 変換の確定は文字を変えないことがあるので、変換中の印が外れることも見る。 */
		private void watch() {
			Editable text = field.getText();

			if (text.getSpanStart(this) < 0) {
				text.setSpan(this, 0, text.length(), Spanned.SPAN_INCLUSIVE_INCLUSIVE);
			}
		}

		/** 変換中の、漢字に変わる前の文字があるか。 */
		private boolean composing() {
			Editable text = field.getText();
			int from = BaseInputConnection.getComposingSpanStart(text);
			int to = BaseInputConnection.getComposingSpanEnd(text);

			for (int at = Math.max(Math.min(from, to), 0); at < Math.max(from, to); at++) {
				if (text.charAt(at) >= CONVERTED) {
					return true;
				}
			}

			return false;
		}

		/** 変わった文字を知らせる。 */
		private void send() {
			String text = field.getText().toString();

			if (!composing() && !text.equals(known)) {
				known = text;
				report.typed(text);
			}
		}

		/** 確定の途中の文字を送らないよう、一連の変更が終わってから知らせる。 */
		private void later() {
			if (!applying) {
				field.removeCallbacks(send);
				field.post(send);
			}
		}

		@Override
		void apply(JSONObject item) {
			String text = item.optString("text");
			String latest = item.optString("items");
			String hint = item.optString("placeholder");

			if (!hint.contentEquals(field.getHint() == null ? "" : field.getHint())) {
				if (search == null) {
					field.setHint(hint);
				} else {
					search.setQueryHint(hint);
				}
			}

			if (search == null && !latest.equals(items)) {
				items = latest;
				field.setAdapter(new ArrayAdapter<>(field.getContext(),
						R.layout.simple_dropdown_item_1line, labels(item)));
			}

			// 変換中と、まだ知らせていない文字があるときは、書き直さない。
			if (!text.equals(known) && !composing()) {
				known = text;

				if (search == null) {
					field.setText(text, false);
					field.setSelection(field.length());
				} else {
					search.setQuery(text, false);
				}

				watch();
			}
		}

		@Override
		boolean types() {
			return true;
		}

		@Override
		public void beforeTextChanged(CharSequence text, int start, int count, int after) {}

		@Override
		public void onTextChanged(CharSequence text, int start, int before, int count) {}

		@Override
		public void afterTextChanged(Editable text) {
			watch();
			later();
		}

		@Override
		public void onSpanAdded(Spannable text, Object span, int start, int end) {}

		@Override
		public void onSpanRemoved(Spannable text, Object span, int start, int end) {
			later();
		}

		@Override
		public void onSpanChanged(Spannable text, Object span, int start, int end, int newStart,
				int newEnd) {}
	}
}
