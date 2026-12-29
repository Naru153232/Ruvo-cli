/** ruvo/background-tasks を、OS の JobScheduler で動かす。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Handler;
import android.os.Looper;
import android.os.PersistableBundle;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;

/**
 * OS が予約の時刻に起こす JobService。JS は画面の中でだけ動く。
 *
 * 画面があれば run を送る。画面のない起動では JS を動かせないので、種類を覚えてすぐに終え、
 * 次にアプリを開いて BackgroundTasks を呼んだときに run を送る。
 * 状態はすべてメインスレッドで扱う (JobService の呼び出しも画面の呼び出しもメインスレッド)。
 */
public final class BackgroundJobs extends JobService {
	private static final String MODULE = "background";
	private static final String[] KINDS = {"refresh", "processing"};
	/** アプリやライブラリの番号と重ならない値。並びは KINDS と同じ。 */
	private static final int[] IDS = {0x52550001, 0x52550002};
	/** 終わりを知らせない処理を打ち切る時間 (ミリ秒)。ほかの OS と合わせる。 */
	private static final long[] LIMITS = {30_000, 10 * 60_000};
	private static final String MISSED = "ruvo.background.missed";
	private static final String EARLIEST = "earliest";

	private static final Handler MAIN = new Handler(Looper.getMainLooper());
	/** 実行中の処理。キーは runId。 */
	private static final Map<String, Run> RUNS = new HashMap<>();
	/** 実行中の種類に届いた予約。同じ番号で今予約すると OS が実行中の処理を止めるので、後で渡す。 */
	private static final Map<String, JobInfo> DEFERRED = new HashMap<>();
	/** JS が受け取れる画面。なければ null。 */
	private static Screen screen;
	private static long last;

	/** 一回分の処理。画面のない起動の後で送り直した分は、service と params がない。 */
	private static final class Run {
		final String id = Long.toString(++last);
		final String kind;
		final JobService service;
		final JobParameters params;
		final Runnable timeout = () -> expire(this);

		Run(String kind, JobService service, JobParameters params) {
			this.kind = kind;
			this.service = service;
			this.params = params;
		}
	}

	/** OS が処理を始めた。true を返すと、jobFinished を呼ぶまで端末は眠らない。 */
	@Override
	public boolean onStartJob(JobParameters params) {
		int index = index(params.getJobId());

		if (index < 0) {
			return false;
		}

		if (screen == null || !screen.ready) {
			missed(this).edit().putBoolean(KINDS[index], true).apply();
			return false;
		}

		run(new Run(KINDS[index], this, params));
		return true;
	}

	/** OS が時間切れや条件の変化で止めた。やり直しは頼まない。 */
	@Override
	public boolean onStopJob(JobParameters params) {
		for (Run run : RUNS.values().toArray(new Run[0])) {
			if (run.params != null && run.params.getJobId() == params.getJobId()) {
				RUNS.remove(run.id);
				MAIN.removeCallbacks(run.timeout);
				emit("expire", run, false);
				scheduleDeferred(getApplicationContext(), run.kind);
			}
		}

		return false;
	}

	private static int index(int id) {
		for (int index = 0; index < IDS.length; index++) {
			if (IDS[index] == id) {
				return index;
			}
		}

		return -1;
	}

	private static SharedPreferences missed(Context context) {
		return context.getSharedPreferences(MISSED, Context.MODE_PRIVATE);
	}

	/** 打ち切りの時刻を決めて、JS に run を送る。 */
	private static void run(Run run) {
		RUNS.put(run.id, run);
		MAIN.postDelayed(run.timeout, LIMITS[run.kind.equals(KINDS[0]) ? 0 : 1]);
		emit("run", run, true);
	}

	private static void emit(String name, Run run, boolean kind) {
		if (screen == null) {
			return;
		}

		try {
			JSONObject data = new JSONObject().put("runId", run.id);

			if (kind) {
				data.put("kind", run.kind);
			}

			screen.view.nativeEvent(MODULE, name, data.toString());
		} catch (JSONException impossible) {
			throw new IllegalStateException(impossible);
		}
	}

	private static void expire(Run run) {
		if (RUNS.containsKey(run.id)) {
			emit("expire", run, false);
			finish(run);
		}
	}

	/** 処理を終え、OS に伝える。 */
	private static void finish(Run run) {
		RUNS.remove(run.id);
		MAIN.removeCallbacks(run.timeout);

		if (run.params != null) {
			Context context = run.service.getApplicationContext();

			run.service.jobFinished(run.params, false);
			// jobFinished が OS に届いた後で、次の予約を渡す。
			MAIN.post(() -> scheduleDeferred(context, run.kind));
		}
	}

	private static boolean running(String kind) {
		for (Run run : RUNS.values()) {
			if (run.params != null && run.kind.equals(kind)) {
				return true;
			}
		}

		return false;
	}

	private static void scheduleDeferred(Context context, String kind) {
		MAIN.post(() -> {
			JobInfo next = running(kind) ? null : DEFERRED.remove(kind);

			if (next != null) {
				context.getSystemService(JobScheduler.class).schedule(next);
			}
		});
	}

	/** 画面の側の窓口。使うアプリと開発ホストの画面が作る。 */
	static final class Screen implements RuvoView.Service {
		private final RuvoView view;
		private final Context context;
		private final Handler handler;
		private final JobScheduler scheduler;
		/** JS が一度でも呼んだか。呼んでいれば、onRun の登録まで進んでいる。 */
		private boolean ready;

		Screen(RuvoView view, Activity activity, Handler handler) {
			this.view = view;
			this.context = activity.getApplicationContext();
			this.handler = handler;
			this.scheduler = context.getSystemService(JobScheduler.class);
			screen = this;
		}

		@Override
		public boolean available() {
			return scheduler != null;
		}

		@Override
		public boolean start(long token, JSONObject request) {
			handler.post(() -> {
				try {
					JSONObject args = new JSONObject(request.optString("args", "{}"));
					Object result = call(request.optString("method"), args);

					view.serviceResult(token, OK, JSON, 0, null,
							String.valueOf(result).getBytes(StandardCharsets.UTF_8));
				} catch (JSONException | RuntimeException failure) {
					view.serviceResult(token, IO, JSON, 0, null, null);
				}

				deliverMissed();
			});
			return true;
		}

		@Override
		public void cancel(long token) {
			// 返事はすぐに作るので、取り消すものはない。
		}

		/** 画面がなくなると JS も終わるので、実行中の処理を終える。 */
		@Override
		public void close() {
			for (Run run : RUNS.values().toArray(new Run[0])) {
				finish(run);
			}

			if (screen == this) {
				screen = null;
			}
		}

		/** 最初の呼び出しの後で、画面のない起動で始まった分を送る。 */
		private void deliverMissed() {
			if (screen != this) {
				return;
			}

			ready = true;
			SharedPreferences saved = missed(context);

			for (String kind : KINDS) {
				if (saved.getBoolean(kind, false)) {
					saved.edit().remove(kind).apply();
					run(new Run(kind, null, null));
				}
			}
		}

		/** 手続きを一つ実行し、結果の JSON の値を返す。 */
		private Object call(String method, JSONObject args) throws JSONException {
			switch (method) {
				case "schedule":
					schedule(args);
					return JSONObject.NULL;
				case "cancel":
					remove(kind(args));
					return JSONObject.NULL;
				case "cancelAll":
					for (int index = 0; index < KINDS.length; index++) {
						remove(index);
					}

					return JSONObject.NULL;
				case "pending":
					return pending();
				case "complete":
					Run run = RUNS.get(args.optString("runId"));

					if (run == null) {
						return false;
					}

					finish(run);
					return true;
				default:
					throw new IllegalArgumentException(method);
			}
		}

		private static int kind(JSONObject args) {
			for (int index = 0; index < KINDS.length; index++) {
				if (KINDS[index].equals(args.optString("kind"))) {
					return index;
				}
			}

			throw new IllegalArgumentException("kind");
		}

		/** 同じ種類の予約を置き換える。 */
		private void schedule(JSONObject args) {
			int index = kind(args);
			JobInfo.Builder job = new JobInfo.Builder(IDS[index],
					new ComponentName(context, BackgroundJobs.class));
			PersistableBundle extras = new PersistableBundle();
			long wait = 0;

			if (args.has(EARLIEST) && !args.isNull(EARLIEST)) {
				double earliest = args.optDouble(EARLIEST);

				extras.putDouble(EARLIEST, earliest);
				wait = Math.max(0, (long) earliest - System.currentTimeMillis());
			}

			job.setMinimumLatency(wait)
					.setRequiredNetworkType(args.optBoolean("network")
							? JobInfo.NETWORK_TYPE_ANY : JobInfo.NETWORK_TYPE_NONE)
					.setRequiresCharging(args.optBoolean("power"))
					.setExtras(extras);

			if (running(KINDS[index])) {
				DEFERRED.put(KINDS[index], job.build());
			} else if (scheduler.schedule(job.build()) != JobScheduler.RESULT_SUCCESS) {
				throw new IllegalStateException("schedule");
			}
		}

		/** 予約を取り消す。始まった処理は止めない。 */
		private void remove(int index) {
			DEFERRED.remove(KINDS[index]);
			missed(context).edit().remove(KINDS[index]).apply();

			if (!running(KINDS[index])) {
				scheduler.cancel(IDS[index]);
			}
		}

		/** まだ始まっていない予約の一覧。 */
		private JSONArray pending() throws JSONException {
			JSONArray list = new JSONArray();

			for (JobInfo job : scheduler.getAllPendingJobs()) {
				int index = index(job.getId());

				if (index >= 0 && !running(KINDS[index])) {
					list.put(describe(index, job));
				}
			}

			for (int index = 0; index < KINDS.length; index++) {
				JobInfo job = DEFERRED.get(KINDS[index]);

				if (job != null) {
					list.put(describe(index, job));
				}
			}

			return list;
		}

		private static JSONObject describe(int index, JobInfo job) throws JSONException {
			PersistableBundle extras = job.getExtras();
			Object earliest = extras.containsKey(EARLIEST)
					? (Object) extras.getDouble(EARLIEST) : JSONObject.NULL;

			return new JSONObject().put("kind", KINDS[index]).put(EARLIEST, earliest);
		}
	}
}
