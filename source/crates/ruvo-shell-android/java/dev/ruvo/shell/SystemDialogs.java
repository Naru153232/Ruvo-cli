/**
 * 警告、メニュー、日付と時刻の選択を、Android の表示で出す。
 *
 * 同時に開くのは一つだけで、順番は SDK が守る。画面の下から出る一覧は標準の部品にないので、
 * Ruvo が描く。
 */
package dev.ruvo.shell;

import android.R;
import android.app.AlertDialog;
import android.app.DatePickerDialog;
import android.app.TimePickerDialog;
import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;
import android.os.Handler;
import android.text.InputType;
import android.text.format.DateFormat;
import android.text.SpannableString;
import android.text.style.ForegroundColorSpan;
import android.view.ContextThemeWrapper;
import android.view.Gravity;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.DatePicker;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import java.util.Calendar;
import java.util.Locale;
import java.util.TimeZone;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** 開いている表示を一つだけ持つ。 */
final class SystemDialogs {
	/** 警告に横に並べられるボタンの数。多いときは一覧にする。 */
	private static final int BUTTONS = 3;
	/** 明るい画面と暗い画面で読める、元に戻せない操作の色。 */
	private static final int DESTRUCTIVE = Color.rgb(0xB9, 0x1C, 0x1C);
	private static final int DESTRUCTIVE_DARK = Color.rgb(0xF8, 0x71, 0x71);

	private final RuvoView view;
	private final Handler handler;
	/** 開いている表示の番号。なければ 0。 */
	private long current;
	/** 開いている表示を閉じる処理。 */
	private Runnable close;
	/** Engine が開発用の診断だけに使う番号。 */
	private static final long DIAGNOSTIC = 0xffff_ffffL;
	/** 中止を受けた SDK が続けて開く警告は、診断を閉じるまで待たせる。 */
	private long waiting;
	private String next;

	/** UI スレッドで応答を受け渡す。 */
	SystemDialogs(RuvoView view, Handler handler) {
		this.view = view;
		this.handler = handler;
	}

	/** Engine の処理が終わってから開く。 */
	void open(String json) {
		handler.post(() -> show(json));
	}

	/** 診断によって閉じる警告にも、中止の応答を一度だけ返す。 */
	private void show(String json) {
		try {
			JSONObject request = new JSONObject(json);
			long id = request.getLong("id");

			if (current == DIAGNOSTIC && id != DIAGNOSTIC) {
				if (waiting != 0) {
					view.dialogAnswered(waiting, -1, "");
				}

				waiting = id;
				next = json;
				return;
			}

			if (current != 0) {
				long previous = current;

				// dismiss に伴う同期・非同期の通知よりも先に番号を外す。
				dismiss(previous);

				if (previous != DIAGNOSTIC) {
					view.dialogAnswered(previous, -1, "");
				}
			}

			current = id;

			switch (request.getString("kind")) {
				case "menu":
					openMenu(request);
					break;
				case "date":
					openDate(request);
					break;
				case "time":
					openTime(request);
					break;
				default:
					openAlert(request);
			}
		} catch (JSONException broken) {
			throw new IllegalStateException(broken);
		}
	}

	/** 答えを待たずに閉じる。待機中の警告も同じ番号で取り消せる。 */
	void cancel(long id) {
		handler.post(() -> {
			if (waiting == id) {
				waiting = 0;
				next = null;
			} else if (current == id) {
				dismiss(id);

				// 診断の差し替えでは、閉じる依頼の直後に新しい診断を開く依頼が届く。
				if (next != null) {
					handler.post(this::resume);
				}
			}
		});
	}

	/** 診断を閉じた後、待っていた警告を一度だけ開く。 */
	private void resume() {
		if (current == 0 && next != null) {
			String json = next;

			waiting = 0;
			next = null;
			show(json);
		}
	}

	/** 開いている表示を、アプリに答えずに閉じる。 */
	private void dismiss(long id) {
		if (current != id) {
			return;
		}

		Runnable shut = close;

		current = 0;
		close = null;

		if (shut != null) {
			shut.run();
		}
	}

	/** 最初の答えだけをアプリに伝える。 */
	private void answer(long id, int button, String text) {
		if (current != id) {
			return;
		}

		current = 0;
		close = null;
		view.dialogAnswered(id, button, text);
		resume();
	}

	/** 現在の配色が暗いかを調べる。 */
	private boolean isDark() {
		return (view.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
				== Configuration.UI_MODE_NIGHT_YES;
	}

	/** 端末の配色に合うテーマを作る。 */
	private Context theme() {
		return new ContextThemeWrapper(view.getContext(), isDark()
				? R.style.Theme_DeviceDefault : R.style.Theme_DeviceDefault_Light);
	}

	/** 元に戻せない操作だけ、文字を赤くする。 */
	private CharSequence label(JSONObject button) {
		SpannableString text = new SpannableString(button.optString("label"));

		if (button.optString("role").equals("destructive")) {
			text.setSpan(new ForegroundColorSpan(isDark() ? DESTRUCTIVE_DARK : DESTRUCTIVE), 0,
					text.length(), 0);
		}

		return text;
	}

	/** 画面の中央に警告を出す。 */
	private void openAlert(JSONObject request) throws JSONException {
		long id = request.getLong("id");
		Context themed = theme();
		AlertDialog.Builder builder = new AlertDialog.Builder(themed);
		JSONArray buttons = request.getJSONArray("buttons");
		EditText field = request.isNull("input") ? null
				: field(themed, builder, request.getJSONObject("input"));
		boolean listed = buttons.length() > BUTTONS;

		if (!request.optString("title").isEmpty()) {
			builder.setTitle(request.optString("title"));
		}

		// 一覧と本文は一緒に出せないので、本文を題名に続ける。
		if (listed) {
			CharSequence[] labels = new CharSequence[buttons.length()];

			for (int at = 0; at < labels.length; at++) {
				labels[at] = label(buttons.getJSONObject(at));
			}

			builder.setItems(labels, (dialog, which) -> answer(id, which, typed(field)));

			if (!request.optString("message").isEmpty()) {
				builder.setTitle(request.optString("title") + "\n" + request.optString("message"));
			}
		} else if (!request.optString("message").isEmpty()) {
			builder.setMessage(request.optString("message"));
		}

		int[] places = places(buttons);

		for (int at = 0; !listed && at < buttons.length(); at++) {
			int index = at;
			CharSequence label = label(buttons.getJSONObject(at));

			switch (places[at]) {
				case AlertDialog.BUTTON_POSITIVE:
					builder.setPositiveButton(label,
							(dialog, which) -> answer(id, index, typed(field)));
					break;
				case AlertDialog.BUTTON_NEGATIVE:
					builder.setNegativeButton(label,
							(dialog, which) -> answer(id, index, typed(field)));
					break;
				default:
					builder.setNeutralButton(label,
							(dialog, which) -> answer(id, index, typed(field)));
			}
		}

		builder.setCancelable(request.optBoolean("cancelable"));

		AlertDialog dialog = builder.create();

		Runnable dismiss = () -> {
			dialog.setOnDismissListener(null);
			dialog.dismiss();
		};

		close = dismiss;
		dialog.setOnDismissListener((closed) -> {
			// 診断の差し替えでは新旧の番号が同じなので、表示自体も照合する。
			if (close == dismiss) {
				answer(id, -1, typed(field));
			}
		});
		dialog.show();

		for (int at = 0; !listed && at < buttons.length(); at++) {
			Button button = dialog.getButton(places[at]);

			button.setEnabled(!buttons.getJSONObject(at).optBoolean("disabled"));
		}
	}

	/** 協定世界時の秒数を、年月日と時分に分ける。 */
	private static Calendar moment(long seconds) {
		Calendar moment = Calendar.getInstance(TimeZone.getTimeZone("UTC"), Locale.ROOT);

		moment.setTimeInMillis(seconds * 1000);
		return moment;
	}

	/** 選べる範囲の端を、部品が使う端末の時差の正午にする。 */
	private static long localNoon(long seconds) {
		Calendar day = moment(seconds);
		Calendar local = Calendar.getInstance();

		local.clear();
		local.set(day.get(Calendar.YEAR), day.get(Calendar.MONTH),
				day.get(Calendar.DAY_OF_MONTH), 12, 0);
		return local.getTimeInMillis();
	}

	/** 日付の選択を開く。 */
	private void openDate(JSONObject request) throws JSONException {
		long id = request.getLong("id");
		Calendar day = moment(request.getLong("value"));
		DatePickerDialog dialog = new DatePickerDialog(theme(),
				(picker, year, month, date) -> answer(id, done(request), String.format(
						Locale.ROOT, "%04d-%02d-%02d", year, month + 1, date)),
				day.get(Calendar.YEAR), day.get(Calendar.MONTH), day.get(Calendar.DAY_OF_MONTH));
		DatePicker picker = dialog.getDatePicker();

		if (!request.isNull("min")) {
			picker.setMinDate(localNoon(request.getLong("min")));
		}

		if (!request.isNull("max")) {
			picker.setMaxDate(localNoon(request.getLong("max")));
		}

		show(id, dialog, request);
	}

	/** 時刻の選択を開く。12 時間か 24 時間かは、端末の設定に合わせる。 */
	private void openTime(JSONObject request) throws JSONException {
		long id = request.getLong("id");
		Calendar time = moment(request.getLong("value"));

		// 標準の時計の画面は刻みを選べないので、回して選ぶ部品を並べる。
		if (request.optInt("step", 1) > 1) {
			openWheels(request, time);
			return;
		}

		show(id, new TimePickerDialog(theme(),
				(picker, hour, minute) -> answer(id, done(request),
						String.format(Locale.ROOT, "%02d:%02d", hour, minute)),
				time.get(Calendar.HOUR_OF_DAY), time.get(Calendar.MINUTE),
				DateFormat.is24HourFormat(view.getContext())), request);
	}

	/** 時刻を回して選ぶ画面を開く。分は刻みの値だけを並べる。 */
	private void openWheels(JSONObject request, Calendar time) throws JSONException {
		long id = request.getLong("id");
		Context themed = theme();
		TimeWheels wheels = new TimeWheels(themed, request.getInt("step"));

		wheels.set(time.get(Calendar.HOUR_OF_DAY), time.get(Calendar.MINUTE));

		AlertDialog dialog = new AlertDialog.Builder(themed)
				.setView(wheels)
				.setNegativeButton(R.string.cancel, null)
				.setPositiveButton(R.string.ok,
						(closed, which) -> answer(id, done(request), wheels.time()))
				.create();

		show(id, dialog, request);
	}

	/** 決めるボタンは、依頼の最後のボタン。 */
	private static int done(JSONObject request) {
		return request.optJSONArray("buttons").length() - 1;
	}

	/** 日付か時刻の選択を出す。決めたときの通知は、閉じた通知より先に届く。 */
	private void show(long id, AlertDialog dialog, JSONObject request) {
		if (!request.optString("title").isEmpty()) {
			dialog.setTitle(request.optString("title"));
		}

		dialog.setOnDismissListener((closed) -> handler.post(() -> answer(id, -1, "")));
		close = dialog::dismiss;
		dialog.show();
	}

	/** やめるボタンを左、最後のボタンを右、残りを端に置く。 */
	private static int[] places(JSONArray buttons) throws JSONException {
		int[] places = new int[buttons.length()];
		boolean hasCancel = false;

		for (int at = buttons.length() - 1; at >= 0 && !hasCancel; at--) {
			if (buttons.getJSONObject(at).optString("role").equals("cancel")) {
				places[at] = AlertDialog.BUTTON_NEGATIVE;
				hasCancel = true;
			}
		}

		// やめるボタンがなければ、2つ目を進むボタンの左隣に置く。
		int[] order = hasCancel
				? new int[] {AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEUTRAL}
				: new int[] {
					AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEGATIVE,
					AlertDialog.BUTTON_NEUTRAL,
				};
		int next = 0;

		for (int at = buttons.length() - 1; at >= 0 && next < order.length; at--) {
			if (places[at] == 0) {
				places[at] = order[next];
				next++;
			}
		}

		return places;
	}

	/** 1行の入力欄を加える。 */
	private EditText field(Context themed, AlertDialog.Builder builder, JSONObject input) {
		EditText field = new EditText(themed);
		FrameLayout frame = new FrameLayout(themed);
		int margin = Math.round(20 * view.getResources().getDisplayMetrics().density);
		boolean secure = input.optBoolean("secure");

		field.setSingleLine(true);
		field.setInputType(InputType.TYPE_CLASS_TEXT
				| (secure ? InputType.TYPE_TEXT_VARIATION_PASSWORD : 0));
		field.setHint(input.optString("placeholder"));
		field.setText(input.optString("value"));
		field.setSelection(field.length());
		frame.setPadding(margin, 0, margin, 0);
		frame.addView(field);
		builder.setView(frame);
		return field;
	}

	/** 入力欄の文字。入力欄がなければ空。 */
	private static String typed(EditText field) {
		return field == null ? "" : field.getText().toString();
	}

	/** 指定した位置からメニューを開く。位置を示すために、見えない View を一時的に置く。 */
	private void openMenu(JSONObject request) throws JSONException {
		long id = request.getLong("id");

		if (!(view.getParent() instanceof ViewGroup)) {
			answer(id, -1, "");
			return;
		}

		float density = view.getResources().getDisplayMetrics().density;
		JSONArray at = request.isNull("at") ? new JSONArray() : request.getJSONArray("at");
		JSONArray buttons = request.getJSONArray("buttons");
		ViewGroup parent = (ViewGroup) view.getParent();
		View anchor = new View(view.getContext());
		FrameLayout.LayoutParams place = new FrameLayout.LayoutParams(1, 1);

		place.leftMargin = view.getLeft() + Math.round((float) at.optDouble(0, 0) * density);
		place.topMargin = view.getTop() + Math.round((float) at.optDouble(1, 0) * density);

		// 元の要素の枠があれば重ねて置き、上下どちらに出すかは OS に任せる。
		JSONArray rect = request.optJSONArray("anchor");

		if (rect != null) {
			place.leftMargin = view.getLeft() + Math.round((float) rect.optDouble(0) * density);
			place.topMargin = view.getTop() + Math.round((float) rect.optDouble(1) * density);
			place.width = Math.max(Math.round((float) rect.optDouble(2) * density), 1);
			place.height = Math.max(Math.round((float) rect.optDouble(3) * density), 1);
		}

		parent.addView(anchor, place);

		PopupMenu popup = new PopupMenu(theme(), anchor, Gravity.START);
		Menu menu = popup.getMenu();

		if (!request.optString("title").isEmpty()) {
			menu.add(Menu.NONE, buttons.length(), Menu.NONE, request.optString("title"))
					.setEnabled(false);
		}

		for (int index = 0; index < buttons.length(); index++) {
			JSONObject button = buttons.getJSONObject(index);
			MenuItem item = menu.add(Menu.NONE, index, Menu.NONE, label(button));

			item.setEnabled(!button.optBoolean("disabled"));

			if (button.optBoolean("checked")) {
				item.setCheckable(true);
				item.setChecked(true);
			}
		}

		popup.setOnMenuItemClickListener((item) -> {
			answer(id, item.getItemId(), "");
			return true;
		});
		popup.setOnDismissListener((closed) -> {
			parent.removeView(anchor);
			// 選んだ通知が閉じた通知より後に届いても、選んだほうを伝える。
			handler.post(() -> answer(id, -1, ""));
		});
		close = popup::dismiss;
		// 置いたばかりの View には位置がないので、配置が終わってから開く。
		anchor.post(() -> {
			if (current == id) {
				popup.show();
			} else {
				parent.removeView(anchor);
			}
		});
	}

	/** 画面が終わるときに、残った表示を閉じる。 */
	void closeAll() {
		waiting = 0;
		next = null;
		dismiss(current);
	}
}
