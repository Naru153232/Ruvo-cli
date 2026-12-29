/** 時、分、午前か午後を、回して選ぶ部品。標準の部品にない、分の刻みに対応する。 */
package dev.ruvo.shell;

import android.content.Context;
import android.text.format.DateFormat;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.NumberPicker;
import java.text.DateFormatSymbols;
import java.util.Locale;

/** 12 時間か 24 時間かは、端末の設定に合わせる。 */
final class TimeWheels extends LinearLayout {
	private final int step;
	/** 24 時間で見せるか。 */
	private final boolean whole;
	private final NumberPicker hour;
	private final NumberPicker minute;
	private final NumberPicker half;

	/** 分は `step` の倍数だけを並べる。 */
	TimeWheels(Context context, int step) {
		super(context);
		this.step = step;
		whole = DateFormat.is24HourFormat(context);
		hour = wheel(context, whole ? 0 : 1, whole ? 23 : 12);
		minute = wheel(context, 0, (59 / step));
		half = wheel(context, 0, 1);

		String[] minutes = new String[59 / step + 1];

		for (int at = 0; at < minutes.length; at++) {
			minutes[at] = String.format("%02d", at * step);
		}

		minute.setDisplayedValues(minutes);
		half.setDisplayedValues(DateFormatSymbols.getInstance().getAmPmStrings());
		half.setVisibility(whole ? GONE : VISIBLE);
		setGravity(Gravity.CENTER);
		addView(hour);
		addView(minute);
		addView(half);
	}

	/** 範囲の数を回して選ぶ部品を作る。数の打ち込みは受けない。 */
	static NumberPicker wheel(Context context, int min, int max) {
		NumberPicker wheel = new NumberPicker(context);

		wheel.setMinValue(min);
		wheel.setMaxValue(max);
		wheel.setDescendantFocusability(ViewGroup.FOCUS_BLOCK_DESCENDANTS);
		return wheel;
	}

	/** 利用者が回したときに呼ぶ処理を決める。 */
	void onChange(Runnable changed) {
		NumberPicker.OnValueChangeListener listener = (wheel, old, latest) -> changed.run();

		hour.setOnValueChangedListener(listener);
		minute.setOnValueChangedListener(listener);
		half.setOnValueChangedListener(listener);
	}

	/** 時刻を選ぶ。刻みの間の分は、前の刻みにする。 */
	void set(int hours, int minutes) {
		hour.setValue(whole ? hours : (hours + 11) % 12 + 1);
		minute.setValue(minutes / step);
		half.setValue(hours / 12);
	}

	/** 選んだ時刻の `HH:MM`。 */
	String time() {
		int hours = whole ? hour.getValue() : hour.getValue() % 12 + half.getValue() * 12;

		return String.format(Locale.ROOT, "%02d:%02d", hours, minute.getValue() * step);
	}
}
