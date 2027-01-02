/**
 * 予約した通知を表示する受け口と、即時の投稿にも使う通知の組み立て。
 *
 * 予約の内容はアプリ専用の設定に保存し、端末の再起動やアプリの更新の後に予約し直す。
 * 時刻は端末の省電力の扱いに合わせて、少し遅れることがある。
 */
package dev.ruvo.shell;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;

import java.util.Map;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** OS が起こすため、状態を持たない。 */
public final class NotificationReceiver extends BroadcastReceiver {
	/** 端末の言語に合わせる。日本語以外では英語にする。 */
	private static String text(String japanese, String english) {
		return java.util.Locale.getDefault().getLanguage().equals("ja") ? japanese : english;
	}

	static final String CHANNEL = "ruvo.local";
	private static final String SOUND_CHANNEL = "ruvo.local.sound";
	private static final String SCHEDULED = "ruvo.local.scheduled";
	private static final String SHOW = "dev.ruvo.shell.SHOW";
	/** Apple の予約の上限に合わせる。 */
	private static final int MAX_SCHEDULED = 64;

	/** 予約の時刻か、再起動と更新の後に呼ばれる。 */
	@Override
	public void onReceive(Context context, Intent intent) {
		String action = intent.getAction();

		if (SHOW.equals(action) && intent.getData() != null) {
			fire(context, intent.getData().getSchemeSpecificPart());
		} else if (Intent.ACTION_BOOT_COMPLETED.equals(action)
				|| Intent.ACTION_MY_PACKAGE_REPLACED.equals(action)) {
			restore(context);
		}
	}

	/** 通知の置き換えと取り消しに使う名前。識別子のない通知は一つの枠を使う。 */
	static String tag(String id) {
		return id.isEmpty() ? CHANNEL : "ruvo.app." + id;
	}

	/** 通知を投稿する。通知かチャンネルが無効なら何もせず false。 */
	static boolean show(Context context, String id, String title, String body, String link,
			int badge, boolean sound) {
		NotificationManager manager = context.getSystemService(NotificationManager.class);

		if (manager == null) {
			return false;
		}

		// 音の有無は別のチャンネルで管理し、利用者が無効にした設定を上書きしない。
		String channelId = sound ? SOUND_CHANNEL : CHANNEL;
		NotificationChannel channel = new NotificationChannel(channelId,
				sound ? text("音付きの予約", "Scheduled reminders with sound")
						: text("アプリからのお知らせ", "App notifications"),
				sound ? NotificationManager.IMPORTANCE_DEFAULT : NotificationManager.IMPORTANCE_LOW);

		if (!sound) {
			channel.setSound(null, null);
			channel.enableVibration(false);
		}

		manager.createNotificationChannel(channel);
		channel = manager.getNotificationChannel(channelId);

		if (!manager.areNotificationsEnabled()
				|| channel == null
				|| channel.getImportance() == NotificationManager.IMPORTANCE_NONE) {
			return false;
		}

		Intent open = new Intent(context, MainActivity.class)
				.setAction(MainActivity.NOTIFICATION)
				// 通知ごとに別の PendingIntent にするため、データを分ける。
				.setData(Uri.fromParts("ruvo-notification", tag(id), null))
				.putExtra(MainActivity.NOTIFICATION_ID, id)
				.putExtra(MainActivity.NOTIFICATION_LINK, link)
				.putExtra(MainActivity.NOTIFICATION_KEY, MainActivity.notificationKey(context))
				.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
		Notification.Builder item = new Notification.Builder(context, channelId)
				.setSmallIcon(android.R.drawable.ic_dialog_info)
				.setContentTitle(title)
				.setContentText(body)
				.setVisibility(Notification.VISIBILITY_PRIVATE)
				.setOnlyAlertOnce(true)
				.setAutoCancel(true)
				.setContentIntent(PendingIntent.getActivity(context, 0, open,
						PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));

		if (badge >= 0) {
			item.setNumber(badge);
		}

		manager.notify(tag(id), 1, item.build());
		return true;
	}

	/** 内容を保存してから予約する。上限を超える場合は false。 */
	static boolean schedule(Context context, String id, String title, String body, String link,
			int badge, long at, boolean sound) {
		SharedPreferences saved = scheduled(context);

		if (!saved.contains(tag(id)) && saved.getAll().size() >= MAX_SCHEDULED) {
			return false;
		}

		String text;

		try {
			text = new JSONObject()
					.put("id", id)
					.put("title", title)
					.put("body", body)
					.put("link", link)
					.put("badge", badge)
					.put("sound", sound)
					.put("at", at)
					.toString();
		} catch (JSONException error) {
			return false;
		}

		saved.edit().putString(tag(id), text).apply();
		alarm(context, tag(id), at);
		return true;
	}

	/** このアプリの予約だけを読み、本文とリンクは JS に返さない。 */
	static String list(Context context) {
		JSONArray items = new JSONArray();

		for (Map.Entry<String, ?> entry : scheduled(context).getAll().entrySet()) {
			if (!(entry.getValue() instanceof String)) {
				continue;
			}

			try {
				JSONObject item = new JSONObject((String) entry.getValue());
				String id = item.getString("id");

				if (!id.isEmpty() && entry.getKey().equals(tag(id))) {
					items.put(new JSONArray().put(id).put(item.getLong("at"))
							.put(item.optBoolean("sound", false)));
				}
			} catch (JSONException invalid) {
				// 破損した一件を飛ばし、残りの予約を返す。
			}
		}

		return items.toString();
	}

	/** 予約と表示済みの通知を消す。 */
	static void cancel(Context context, String id) {
		unschedule(context, tag(id));

		NotificationManager manager = context.getSystemService(NotificationManager.class);

		if (manager != null) {
			manager.cancel(tag(id), 1);
		}
	}

	/** このアプリの予約と表示済みの通知をすべて消す。 */
	static void cancelAll(Context context) {
		for (String tag : scheduled(context).getAll().keySet()) {
			unschedule(context, tag);
		}

		NotificationManager manager = context.getSystemService(NotificationManager.class);

		if (manager != null) {
			manager.cancelAll();
		}
	}

	/** 同じ名前の予約を取りやめる。すぐに出す通知で置き換える場合にも使う。 */
	static void unschedule(Context context, String tag) {
		AlarmManager alarms = context.getSystemService(AlarmManager.class);
		PendingIntent pending = PendingIntent.getBroadcast(context, 0, showIntent(context, tag),
				PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_NO_CREATE);

		if (alarms != null && pending != null) {
			alarms.cancel(pending);
			pending.cancel();
		}

		scheduled(context).edit().remove(tag).apply();
	}

	/** 予約の一覧。 */
	private static SharedPreferences scheduled(Context context) {
		return context.getSharedPreferences(SCHEDULED, Context.MODE_PRIVATE);
	}

	/** 予約を区別する宛先。 */
	private static Intent showIntent(Context context, String tag) {
		return new Intent(context, NotificationReceiver.class)
				.setAction(SHOW)
				.setData(Uri.fromParts("ruvo-schedule", tag, null));
	}

	/** 端末が休止中でも起こす。正確な時刻の権限は求めない。 */
	private static void alarm(Context context, String tag, long at) {
		AlarmManager alarms = context.getSystemService(AlarmManager.class);

		if (alarms != null) {
			alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at,
					PendingIntent.getBroadcast(context, 0, showIntent(context, tag),
							PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
		}
	}

	/** 時刻になった予約を表示し、一覧から除く。取り消し済みなら何もしない。 */
	private void fire(Context context, String tag) {
		String text = scheduled(context).getString(tag, null);

		if (text == null) {
			return;
		}

		try {
			JSONObject item = new JSONObject(text);

			// 予約し直す前の呼び出しが遅れて届いた場合は、新しい予約を残す。
			if (item.getLong("at") > System.currentTimeMillis() + 1000) {
				return;
			}

			scheduled(context).edit().remove(tag).apply();
			show(context, item.getString("id"), item.getString("title"), item.getString("body"),
					item.getString("link"), item.getInt("badge"), item.optBoolean("sound", false));
		} catch (JSONException error) {
			scheduled(context).edit().remove(tag).apply();
		} catch (SecurityException error) {
			// 取り下げられた許可では表示しない。
		}
	}

	/** 再起動で失われた予約を戻す。時刻を過ぎた分はすぐに届く。 */
	private void restore(Context context) {
		for (Map.Entry<String, ?> saved : scheduled(context).getAll().entrySet()) {
			try {
				JSONObject item = new JSONObject(String.valueOf(saved.getValue()));

				alarm(context, saved.getKey(), item.getLong("at"));
			} catch (JSONException error) {
				scheduled(context).edit().remove(saved.getKey()).apply();
			}
		}
	}
}
