/**
 * Activity の UI スレッドで、明示的に許可されたローカル通知を扱う。
 * 端末の判定を毎回読み、起動時の照会だけではチャンネルも作らない。
 */
package dev.ruvo.shell;

import android.Manifest;
import android.app.Activity;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Handler;

/** 一つのビューが所有する。Rust の Host が返答を受け取るまでは次の表示を受け付けない。 */
final class LocalNotifications implements RuvoView.Notifications {
	private static final String CHANNEL = NotificationReceiver.CHANNEL;
	private static final int REQUEST_CODE = 0x5611;
	private static final int QUERY = 0;
	private static final int REQUEST = 1;
	private static final int SHOW = 2;
	private static final int POST = 3;
	private static final int CANCEL = 4;
	private static final int CANCEL_ALL = 5;
	private static final int BADGE = 6;
	private static final int LIST = 7;
	private static final int UNSCHEDULE = 8;
	private static final int SCHEDULE = 9;
	private static final int SCHEDULE_SOUND = 10;
	private static final int PROMPT = 0;
	private static final int GRANTED = 1;
	private static final int DENIED = 2;
	private static final int POSTED = 3;
	private static final int UNAVAILABLE = 4;
	private static final int FAILED = 6;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private long pending;
	private long asking;

	/** Activity が終了するとビューと一緒に破棄する。 */
	LocalNotifications(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** OS がサービスを提供しているかを調べる。 */
	@Override
	public boolean available() {
		return activity.getSystemService(NotificationManager.class) != null;
	}

	/** 起動時は JNI 内でホストを構築中のため、処理は必ず次のイベントに回す。 */
	@Override
	public boolean start(long token, int action, String title, String body, String id, String link,
			int badge, long at) {
		if (pending != 0 || token <= 0) {
			return false;
		}

		if (asking != 0 && action == REQUEST) {
			return false;
		}

		pending = token;

		if (handler.post(() -> run(token, action, title, body, id, link, badge, at))) {
			return true;
		}

		pending = 0;
		return false;
	}

	/** OS に渡した確認画面は閉じず、後から届く決定を別の依頼に転送しない。 */
	@Override
	public void cancel(long token) {
		if (token == pending) {
			pending = 0;
		}
	}

	/** 許可、アプリ全体とチャンネル単位の無効化をすべて反映する。 */
	private int state() {
		NotificationManager manager = activity.getSystemService(NotificationManager.class);

		if (manager == null) {
			return UNAVAILABLE;
		}

		if (Build.VERSION.SDK_INT >= 33
				&& activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
						!= PackageManager.PERMISSION_GRANTED) {
			boolean decided = activity.getSharedPreferences(CHANNEL, Context.MODE_PRIVATE)
					.getBoolean("decided", false);

			return decided || activity.shouldShowRequestPermissionRationale(
					Manifest.permission.POST_NOTIFICATIONS) ? DENIED : PROMPT;
		}

		if (!manager.areNotificationsEnabled()) {
			return DENIED;
		}

		NotificationChannel channel = manager.getNotificationChannel(CHANNEL);

		if (channel != null && channel.getImportance() == NotificationManager.IMPORTANCE_NONE) {
			return DENIED;
		}

		return GRANTED;
	}

	/** 確認、投稿と予約はフォーカスのある画面からだけ行う。照会と取り消しはいつでも行える。 */
	private void run(long token, int action, String title, String body, String id, String link,
			int badge, long at) {
		if (pending != token || view.hostId() == 0) {
			return;
		}

		try {
			int result = state();
			boolean visible = view.isAttachedToWindow() && view.hasWindowFocus();

			if (result == UNAVAILABLE) {
				finish(token, result);
				return;
			}

			if (action == LIST) {
				String items = NotificationReceiver.list(activity);

				pending = 0;
				Native.scheduledNotifications(view.hostId(), token, items);
				view.flush();
				return;
			} else if (action == UNSCHEDULE) {
				NotificationReceiver.unschedule(activity, NotificationReceiver.tag(id));
				result = POSTED;
			} else if (action == CANCEL) {
				NotificationReceiver.cancel(activity, id);
				result = POSTED;
			} else if (action == CANCEL_ALL) {
				NotificationReceiver.cancelAll(activity);
				result = POSTED;
			} else if (action == BADGE) {
				// Android には、アイコンの数だけを変える標準の API がない。
				result = UNAVAILABLE;
			} else if (action != QUERY && !visible) {
				result = DENIED;
			} else if (action == REQUEST && result == PROMPT && Build.VERSION.SDK_INT >= 33) {
				asking = token;
				activity.requestPermissions(
						new String[] { Manifest.permission.POST_NOTIFICATIONS }, REQUEST_CODE);
				return;
			} else if (action == SCHEDULE || action == SCHEDULE_SOUND) {
				// 設定照会中に期限を過ぎても、即時の投稿には切り替えない。
				if (result != GRANTED) {
					result = DENIED;
				} else if (id.isEmpty() || at <= System.currentTimeMillis()) {
					result = FAILED;
				} else {
					result = NotificationReceiver.schedule(activity, id, title, body, link,
							badge, at, action == SCHEDULE_SOUND) ? POSTED : FAILED;
				}
			} else if (action == SHOW || action == POST) {
				result = result == GRANTED
						? post(title, body, id, link, badge, at)
						: result == PROMPT ? DENIED : result;
			}

			finish(token, result);
		} catch (SecurityException rejected) {
			if (asking == token) {
				asking = 0;
			}

			finish(token, DENIED);
		} catch (RuntimeException error) {
			if (asking == token) {
				asking = 0;
			}

			finish(token, FAILED);
		}
	}

	/** 日時があれば予約し、なければすぐに出す。同じ識別子の予約と表示は置き換える。 */
	private int post(String title, String body, String id, String link, int badge, long at) {
		if (at > System.currentTimeMillis()) {
			return NotificationReceiver.schedule(activity, id, title, body, link, badge, at, false)
					? POSTED : FAILED;
		}

		NotificationReceiver.unschedule(activity, NotificationReceiver.tag(id));
		return NotificationReceiver.show(activity, id, title, body, link, badge, false) ? POSTED : DENIED;
	}

	/** 関係する OS 応答だけを処理し、決定の有無だけをアプリ専用領域に覚える。 */
	@Override
	public boolean receive(int code, String[] permissions, int[] results) {
		if (code != REQUEST_CODE || asking == 0) {
			return false;
		}

		long token = asking;

		asking = 0;

		try {
			if (results.length == 0) {
				finish(token, state());
			} else if (results.length == 1 && permissions.length == 1
					&& Manifest.permission.POST_NOTIFICATIONS.equals(permissions[0])) {
				activity.getSharedPreferences(CHANNEL, Context.MODE_PRIVATE)
						.edit().putBoolean("decided", true).apply();
				finish(token, state());
			} else {
				finish(token, FAILED);
			}
		} catch (RuntimeException error) {
			finish(token, FAILED);
		}

		return true;
	}

	/** 完了から新しい依頼が発生しても古い処理を二度完了させない。 */
	private void finish(long token, int code) {
		if (pending != token || view.hostId() == 0) {
			return;
		}

		pending = 0;
		Native.notificationResult(view.hostId(), token, code);
		view.flush();
	}
}
