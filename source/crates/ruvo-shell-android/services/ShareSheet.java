/** OS の共有の一覧を開き、共有先が選ばれたか閉じられたかを返す。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.Build;
import android.os.Handler;

import org.json.JSONObject;

import java.security.SecureRandom;

/** 共有を使うアプリと開発ホストだけがコンパイルする。 */
final class ShareSheet implements RuvoView.Service {
	private static final String CHOSEN = "dev.ruvo.shell.SHARE_CHOSEN";
	/** 閉じた通知より少し遅れて届く選択の通知を待つ時間。 */
	private static final int SETTLE_MS = 500;
	private static int nextCode = 0x7000;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private long pending;
	private int opened;
	private BroadcastReceiver receiver;
	/** 選択の通知を見分ける値。古い Android では、ほかのアプリも同じ名前の通知を送れる。 */
	private long key;

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	ShareSheet(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** 共有の一覧は、すべての端末にある。 */
	@Override
	public boolean available() {
		return true;
	}

	/** JNI から戻った後に一覧を開く。 */
	@Override
	public boolean start(long token, JSONObject request) {
		if (pending != 0) {
			return false;
		}

		pending = token;
		handler.post(() -> open(token, request));
		return true;
	}

	/** 開いた一覧を閉じる。 */
	@Override
	public void cancel(long token) {
		if (pending != token) {
			return;
		}

		if (opened != 0) {
			activity.finishActivity(opened);
		}

		release();
	}

	/** 画面の破棄に合わせて受信を解除する。 */
	@Override
	public void close() {
		release();
	}

	/** 一覧が閉じた。選択の通知がなければ、取り消しとする。 */
	@Override
	public boolean receive(int request) {
		if (opened == 0 || request != opened) {
			return false;
		}

		long token = pending;

		handler.postDelayed(() -> finish(token, RuvoView.Service.CANCELLED), SETTLE_MS);
		return true;
	}

	/** 文字とリンクを一つの本文にして渡す。 */
	private void open(long token, JSONObject request) {
		if (pending != token) {
			return;
		}

		if (!view.isAttachedToWindow() || !view.hasWindowFocus() || activity.isFinishing()) {
			finish(token, RuvoView.Service.DENIED);
			return;
		}

		String title = request.optString("title");
		String text = request.optString("text");
		String url = request.optString("url");
		String content = text.isEmpty() ? url : url.isEmpty() ? text : text + "\n" + url;
		Intent send = new Intent(Intent.ACTION_SEND)
				.setType("text/plain")
				.putExtra(Intent.EXTRA_TEXT, content);

		if (!title.isEmpty()) {
			send.putExtra(Intent.EXTRA_SUBJECT, title).putExtra(Intent.EXTRA_TITLE, title);
		}

		if (nextCode > 0x7fff) {
			nextCode = 0x7000;
		}

		int code = nextCode++;

		try {
			key = new SecureRandom().nextLong();
			listen(token);
			// 共有先の名前を OS が書き足すので、書き換え可能にする。宛先はこのアプリに限る。
			int flags = PendingIntent.FLAG_UPDATE_CURRENT
					| (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
			PendingIntent chosen = PendingIntent.getBroadcast(activity, code,
					new Intent(CHOSEN).setPackage(activity.getPackageName()).putExtra("key", key),
					flags);
			Intent chooser = Intent.createChooser(
					send, title.isEmpty() ? null : title, chosen.getIntentSender());

			opened = code;
			activity.startActivityForResult(chooser, code);
		} catch (ActivityNotFoundException missing) {
			finish(token, RuvoView.Service.UNAVAILABLE);
		} catch (RuntimeException failure) {
			finish(token, RuvoView.Service.IO);
		}
	}

	/** このアプリだけに届く選択の通知を受け取る。 */
	@SuppressWarnings("UnspecifiedRegisterReceiverFlag")
	private void listen(long token) {
		receiver = new BroadcastReceiver() {
			/** 共有先が選ばれた。その先で送信したかは分からない。 */
			@Override
			public void onReceive(Context context, Intent intent) {
				if (isChosen(intent)) {
					finish(token, RuvoView.Service.OK);
				}
			}
		};
		IntentFilter filter = new IntentFilter(CHOSEN);

		if (Build.VERSION.SDK_INT >= 33) {
			activity.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED);
		} else {
			activity.registerReceiver(receiver, filter);
		}
	}

	/** このアプリが渡した値を持つ通知か。読めない値を送られても終了しない。 */
	private boolean isChosen(Intent intent) {
		try {
			return intent.hasExtra("key") && intent.getLongExtra("key", 0) == key;
		} catch (RuntimeException broken) {
			return false;
		}
	}

	/** 今の依頼の結果だけを一度返す。 */
	private void finish(long token, int code) {
		if (pending != token) {
			return;
		}

		release();
		view.serviceResult(token, code, RuvoView.Service.DONE, 0, null, null);
	}

	/** 待機を終えて、受信を解除する。 */
	private void release() {
		pending = 0;
		opened = 0;

		if (receiver != null) {
			activity.unregisterReceiver(receiver);
			receiver = null;
		}
	}
}
