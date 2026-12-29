/** 端末のカレンダーの予定の読み書き (ruvo/calendar)。Android に標準のリマインダーはないので扱わない。 */
package dev.ruvo.shell;

import android.Manifest;
import android.app.Activity;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.provider.CalendarContract.Calendars;
import android.provider.CalendarContract.Events;
import android.provider.CalendarContract.Instances;
import android.provider.CalendarContract.Reminders;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.time.Instant;
import java.time.LocalDate;
import java.time.ZoneId;
import java.time.ZoneOffset;
import java.util.HashSet;
import java.util.Set;

/** カレンダーを使うアプリだけがコンパイルする。 */
final class CalendarEvents extends PermissionService {
	private static final String READ = Manifest.permission.READ_CALENDAR;
	private static final String WRITE = Manifest.permission.WRITE_CALENDAR;
	/** iOS と同じく、一度に読める期間は 4 年まで。 */
	private static final long MAX_RANGE = 4L * 366 * 24 * 60 * 60 * 1000;

	CalendarEvents(RuvoView view, Activity activity, Handler handler) {
		super(view, activity, handler, 0x6102);
	}

	@Override
	String module() {
		return "calendar";
	}

	/** 予定の追加は書き込みだけ、ほかは読み書きの許可を求める。 */
	@Override
	String[] permissions(String method, JSONObject args) throws Failure {
		if ("reminder".equals(args.optString("entity")) || method.endsWith("Reminder")
				|| "reminders".equals(method)) {
			throw new Failure(RuvoView.Service.UNAVAILABLE);
		}

		if ("status".equals(method)) {
			return new String[0];
		}

		if ("createEvent".equals(method) && granted(WRITE) && !granted(READ)) {
			return new String[] {WRITE};
		}

		return args.optBoolean("writeOnly") ? new String[] {WRITE} : new String[] {READ, WRITE};
	}

	@Override
	Object perform(String method, JSONObject args) throws Exception {
		switch (method) {
			case "status":
				return status();
			case "requestAccess":
				return true;
			case "calendars":
				return calendars();
			case "events":
				return events(args);
			case "createEvent":
				return create(args);
			case "updateEvent":
				return update(args);
			case "removeEvent":
				return remove(args);
			default:
				throw new Failure(INVALID);
		}
	}

	private String status() {
		if (granted(READ, WRITE)) {
			return "authorized";
		}

		if (granted(WRITE)) {
			return "writeOnly";
		}

		return asked(WRITE) ? "denied" : "notDetermined";
	}

	private ContentResolver resolver() {
		return activity.getContentResolver();
	}

	private JSONArray calendars() throws JSONException {
		JSONArray result = new JSONArray();
		long fallback = defaultCalendar();

		try (Cursor cursor = resolver().query(Calendars.CONTENT_URI, new String[] {
				Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME, Calendars.CALENDAR_COLOR,
				Calendars.CALENDAR_ACCESS_LEVEL,
		}, null, null, Calendars._ID)) {
			while (cursor != null && cursor.moveToNext()) {
				result.put(new JSONObject()
						.put("id", Long.toString(cursor.getLong(0)))
						.put("title", cursor.isNull(1) ? "" : cursor.getString(1))
						.put("color", String.format(java.util.Locale.ROOT, "#%06x", cursor.getInt(2) & 0xffffff))
						.put("writable", cursor.getInt(3) >= Calendars.CAL_ACCESS_CONTRIBUTOR)
						.put("isDefault", cursor.getLong(0) == fallback));
			}
		}

		return result;
	}

	/** 書き込めるカレンダーから、主なものを先に選ぶ。書き込みだけの許可では読めないので -1。 */
	private long defaultCalendar() {
		if (!granted(READ)) {
			return -1;
		}

		try (Cursor cursor = resolver().query(Calendars.CONTENT_URI, new String[] {Calendars._ID},
				Calendars.CALENDAR_ACCESS_LEVEL + ">=" + Calendars.CAL_ACCESS_CONTRIBUTOR, null,
				Calendars.IS_PRIMARY + " DESC, " + Calendars.VISIBLE + " DESC, " + Calendars._ID)) {
			return cursor != null && cursor.moveToFirst() ? cursor.getLong(0) : -1;
		}
	}

	/** 期間内の予定を返す。繰り返しは一回ごとに並ぶ。 */
	private JSONArray events(JSONObject args) throws JSONException, Failure {
		long start = args.getLong("start");
		long end = args.getLong("end");

		if (end <= start) {
			throw new Failure(INVALID);
		}

		Uri.Builder uri = Instances.CONTENT_URI.buildUpon();

		ContentUris.appendId(uri, start);
		ContentUris.appendId(uri, Math.min(end, start + MAX_RANGE));

		Set<String> chosen = null;
		JSONArray ids = args.optJSONArray("calendarIds");

		if (ids != null) {
			chosen = new HashSet<>();

			for (int index = 0; index < ids.length(); index++) {
				chosen.add(ids.getString(index));
			}
		}

		JSONArray result = new JSONArray();

		try (Cursor cursor = resolver().query(uri.build(), new String[] {
				Instances.EVENT_ID, Instances.CALENDAR_ID, Instances.TITLE, Instances.BEGIN, Instances.END,
				Instances.ALL_DAY, Instances.EVENT_LOCATION, Instances.DESCRIPTION,
				Instances.CUSTOM_APP_URI,
		}, null, null, Instances.BEGIN)) {
			while (cursor != null && cursor.moveToNext()) {
				String calendar = Long.toString(cursor.getLong(1));

				if (chosen != null && !chosen.contains(calendar)) {
					continue;
				}

				boolean allDay = cursor.getInt(5) != 0;

				result.put(new JSONObject()
						.put("id", Long.toString(cursor.getLong(0)))
						.put("calendarId", calendar)
						.put("title", cursor.isNull(2) ? "" : cursor.getString(2))
						.put("start", allDay ? localMidnight(cursor.getLong(3)) : cursor.getLong(3))
						// 終日の終わりは、iOS と同じく最後の日の終わりにする。
						.put("end", allDay ? localMidnight(cursor.getLong(4)) - 1000 : cursor.getLong(4))
						.put("allDay", allDay)
						.put("location", value(cursor, 6))
						.put("notes", value(cursor, 7))
						.put("url", value(cursor, 8)));
			}
		}

		return result;
	}

	private static Object value(Cursor cursor, int column) {
		String text = cursor.getString(column);

		return text == null || text.isEmpty() ? JSONObject.NULL : text;
	}

	/** 終日の予定は UTC の 0 時で保存されるので、同じ日付の端末の 0 時にする。 */
	private static long localMidnight(long utc) {
		return Instant.ofEpochMilli(utc).atZone(ZoneOffset.UTC).toLocalDate()
				.atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli();
	}

	private static LocalDate localDate(long millis) {
		return Instant.ofEpochMilli(millis).atZone(ZoneId.systemDefault()).toLocalDate();
	}

	private static long utcMidnight(LocalDate date) {
		return date.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli();
	}

	/** 開始、終了、終日の指定を、保存する列にする。 */
	private static void time(ContentValues values, long start, long end, boolean allDay) throws Failure {
		if (end < start) {
			throw new Failure(INVALID);
		}

		values.put(Events.ALL_DAY, allDay ? 1 : 0);

		if (allDay) {
			values.put(Events.DTSTART, utcMidnight(localDate(start)));
			values.put(Events.DTEND, utcMidnight(localDate(end > start ? end - 1 : end).plusDays(1)));
			values.put(Events.EVENT_TIMEZONE, "UTC");
		} else {
			values.put(Events.DTSTART, start);
			values.put(Events.DTEND, end);
			values.put(Events.EVENT_TIMEZONE, ZoneId.systemDefault().getId());
		}
	}

	/** 時刻のほかの項目。指定しない項目は変えない。 */
	private void details(ContentValues values, JSONObject args) throws JSONException {
		put(values, Events.TITLE, args, "title");
		put(values, Events.EVENT_LOCATION, args, "location");
		put(values, Events.DESCRIPTION, args, "notes");

		// Android の予定に URL の欄はないので、このアプリの欄に入れる。
		if (args.has("url")) {
			values.put(Events.CUSTOM_APP_URI, args.getString("url"));
			values.put(Events.CUSTOM_APP_PACKAGE, activity.getPackageName());
		}
	}

	private static void put(ContentValues values, String column, JSONObject args, String name)
			throws JSONException {
		if (args.has(name) && !args.isNull(name)) {
			values.put(column, args.getString(name));
		}
	}

	private JSONObject create(JSONObject args) throws JSONException, Failure {
		long calendar = args.has("calendarId") ? Long.parseLong(args.getString("calendarId"))
				: defaultCalendar();

		// 書き込みだけの許可では、書き込み先を calendarId で指定する。
		if (calendar < 0) {
			throw new Failure(RuvoView.Service.UNAVAILABLE);
		}

		ContentValues values = new ContentValues();

		values.put(Events.CALENDAR_ID, calendar);
		time(values, args.getLong("start"), args.getLong("end"), args.optBoolean("allDay"));
		details(values, args);

		Uri uri = resolver().insert(Events.CONTENT_URI, values);

		if (uri == null) {
			throw new Failure(RuvoView.Service.IO);
		}

		long id = ContentUris.parseId(uri);

		alarms(id, args.optJSONArray("alarms"));

		return new JSONObject().put("id", Long.toString(id));
	}

	/** 繰り返しの予定は、時刻を変えられない。ほかの項目は、すべての回が変わる。 */
	private JSONObject update(JSONObject args) throws JSONException, Failure {
		long id = Long.parseLong(args.getString("id"));
		ContentValues values = new ContentValues();

		try (Cursor cursor = find(id)) {
			if (cursor == null || !cursor.moveToFirst()) {
				throw new Failure(INVALID);
			}

			if (args.has("start") || args.has("end") || args.has("allDay")) {
				if (!cursor.isNull(0)) {
					throw new Failure(INVALID);
				}

				boolean wasAllDay = cursor.getInt(3) != 0;
				long start = wasAllDay ? localMidnight(cursor.getLong(1)) : cursor.getLong(1);
				long end = wasAllDay ? localMidnight(cursor.getLong(2)) - 1000 : cursor.getLong(2);

				time(values, args.optLong("start", start), args.optLong("end", end),
						args.optBoolean("allDay", wasAllDay));
			}
		}

		if (args.has("calendarId")) {
			values.put(Events.CALENDAR_ID, Long.parseLong(args.getString("calendarId")));
		}

		details(values, args);

		Uri uri = ContentUris.withAppendedId(Events.CONTENT_URI, id);

		if (values.size() > 0 && resolver().update(uri, values, null, null) == 0) {
			throw new Failure(RuvoView.Service.IO);
		}

		alarms(id, args.optJSONArray("alarms"));

		return new JSONObject().put("id", Long.toString(id));
	}

	/** 消されていない予定の、繰り返し、開始、終了、終日。 */
	private Cursor find(long id) {
		return resolver().query(ContentUris.withAppendedId(Events.CONTENT_URI, id), new String[] {
				Events.RRULE, Events.DTSTART, Events.DTEND, Events.ALL_DAY,
		}, Events.DELETED + "=0", null, null);
	}

	/** 繰り返しは、future でなければ最初の一回だけを取り消す。 */
	private boolean remove(JSONObject args) throws JSONException {
		long id = Long.parseLong(args.getString("id"));
		boolean once = false;
		long start = 0;

		try (Cursor cursor = find(id)) {
			if (cursor == null || !cursor.moveToFirst()) {
				return false;
			}

			once = !cursor.isNull(0) && !args.optBoolean("future");
			start = cursor.getLong(1);
		}

		if (once) {
			ContentValues values = new ContentValues();

			values.put(Events.ORIGINAL_INSTANCE_TIME, start);
			values.put(Events.STATUS, Events.STATUS_CANCELED);

			return resolver().insert(
					ContentUris.withAppendedId(Events.CONTENT_EXCEPTION_URI, id), values) != null;
		}

		return resolver().delete(ContentUris.withAppendedId(Events.CONTENT_URI, id), null, null) > 0;
	}

	/** 開始の何分前に知らせるかを置き換える。指定がなければ変えない。 */
	private void alarms(long event, JSONArray minutes) throws JSONException {
		if (minutes == null) {
			return;
		}

		// 書き込みだけの許可では前の通知を読めないが、削除はできる。
		resolver().delete(Reminders.CONTENT_URI, Reminders.EVENT_ID + "=" + event, null);

		for (int index = 0; index < minutes.length(); index++) {
			ContentValues values = new ContentValues();

			values.put(Reminders.EVENT_ID, event);
			values.put(Reminders.MINUTES, minutes.getInt(index));
			values.put(Reminders.METHOD, Reminders.METHOD_ALERT);
			resolver().insert(Reminders.CONTENT_URI, values);
		}
	}
}
