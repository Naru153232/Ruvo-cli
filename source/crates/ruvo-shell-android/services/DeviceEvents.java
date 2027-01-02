/** 端末のセンサーと状態を、ruvo/motion と ruvo/system の機能として TS に届ける。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.ContentObserver;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.media.AudioDeviceCallback;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.view.WindowManager;
import android.os.BatteryManager;
import android.os.Build;
import android.os.Handler;
import android.os.PowerManager;
import android.os.SystemClock;
import android.provider.Settings;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TimeZone;

/**
 * 値の形と単位は iOS の実装に合わせる。すべて UI スレッドで扱う。
 *
 * センサーと通知の登録は、始めた名前ごとに解除の処理を覚え、画面が隠れている間は届けない。
 */
final class DeviceEvents implements RuvoView.Service {
	private static final String MOTION = "motion";
	private static final String SYSTEM = "system";
	private static final int ACTIVITY_REQUEST = 4243;
	/** openURL が受け付ける種類。 */
	private static final List<String> URL_SCHEMES =
			Arrays.asList("https", "http", "mailto", "tel", "sms", "facetime", "maps", "itms-apps");

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	/** 名前から、登録を解除する処理。 */
	private final Map<String, Runnable> watching = new HashMap<>();
	private boolean hidden;
	/** setBrightness で決めた、このアプリの画面だけの明るさ。なければ負。 */
	private float ownBrightness = -1;
	/** 隠れている間に変わった状態の、名前ごとの最後の値。戻ったときに送る。 */
	private final Map<String, String> missed = new LinkedHashMap<>();

	DeviceEvents(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	@Override
	public boolean available() {
		return true;
	}

	/** 画面が隠れている間は値を送らず、戻ったときに変わった状態の最後の値を送る。 */
	@Override
	public void setHidden(boolean value) {
		hidden = value;

		if (!value) {
			// アプリに前面へ戻ったことが伝わった後に送る。
			handler.post(this::sendMissed);
		}
	}

	private void sendMissed() {
		if (hidden) {
			return;
		}

		for (Map.Entry<String, String> entry : missed.entrySet()) {
			view.nativeEvent(SYSTEM, entry.getKey(), entry.getValue());
		}

		missed.clear();
	}

	@Override
	public boolean start(long token, JSONObject request) {
		String module = request.optString("module");
		String method = request.optString("method");

		handler.post(() -> {
			try {
				JSONObject args = new JSONObject(request.optString("args", "{}"));
				Object result = MOTION.equals(module) ? motion(method, args) : system(method, args);
				reply(token, RuvoView.Service.OK, result);
			} catch (Unavailable missing) {
				reply(token, missing.code, null);
			} catch (JSONException | RuntimeException invalid) {
				reply(token, RuvoView.Service.IO, null);
			}
		});
		return true;
	}

	@Override
	public void cancel(long token) {
		// 返事はすぐに作るので、取り消すものはない。
	}

	@Override
	public void close() {
		for (Runnable stop : watching.values()) {
			stop.run();
		}

		watching.clear();
		missed.clear();
		view.setKeepScreenOn(false);
	}

	/** 使えない理由。 */
	private static final class Unavailable extends Exception {
		final int code;

		Unavailable(int code) {
			this.code = code;
		}
	}

	private void reply(long token, int code, Object value) {
		String text = value == null ? "null" : value instanceof String
				? JSONObject.quote((String) value) : value.toString();
		view.serviceResult(token, code, RuvoView.Service.JSON, 0, null,
				code == RuvoView.Service.OK ? text.getBytes(StandardCharsets.UTF_8) : null);
	}

	private void emit(String module, String name, Object data) {
		String text = data == null ? "null" : data.toString();

		if (!hidden) {
			missed.remove(name);
			view.nativeEvent(module, name, text);
		} else if (SYSTEM.equals(module) && !"screenshot".equals(name)) {
			// センサーの値と撮影の通知は、その時だけのものなので残さない。
			missed.put(name, text);
		}
	}

	private void stop(String key) {
		Runnable remove = watching.remove(key);

		if (remove != null) {
			remove.run();
		}

		if (key.startsWith("system.")) {
			missed.remove(key.substring("system.".length()));
		}
	}

	private Object motion(String method, JSONObject args) throws JSONException, Unavailable {
		SensorManager manager = (SensorManager) activity.getSystemService(Context.SENSOR_SERVICE);

		switch (method) {
			case "availability":
				return new JSONObject()
						.put("accelerometer", has(manager, Sensor.TYPE_ACCELEROMETER))
						.put("gyroscope", has(manager, Sensor.TYPE_GYROSCOPE))
						.put("magnetometer", has(manager, Sensor.TYPE_MAGNETIC_FIELD))
						.put("deviceMotion", has(manager, Sensor.TYPE_ROTATION_VECTOR))
						.put("altimeter", has(manager, Sensor.TYPE_PRESSURE))
						.put("pedometer", has(manager, Sensor.TYPE_STEP_COUNTER));
			case "start":
				startSensor(manager, args.getString("sensor"),
						(int) Math.max(10, Math.min(1000, args.optDouble("interval", 100))));
				return null;
			case "stop":
				stop("motion." + args.optString("sensor"));
				return null;
			case "stopAll":
				for (String key : watching.keySet().toArray(new String[0])) {
					if (key.startsWith("motion.")) {
						stop(key);
					}
				}

				return null;
			default:
				throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}
	}

	private static boolean has(SensorManager manager, int type) {
		return manager.getDefaultSensor(type) != null;
	}

	private void startSensor(SensorManager manager, String name, int interval) throws Unavailable {
		int type;

		switch (name) {
			case "accelerometer":
				type = Sensor.TYPE_ACCELEROMETER;
				break;
			case "gyroscope":
				type = Sensor.TYPE_GYROSCOPE;
				break;
			case "magnetometer":
				type = Sensor.TYPE_MAGNETIC_FIELD;
				break;
			case "deviceMotion":
				type = Sensor.TYPE_ROTATION_VECTOR;
				break;
			case "altimeter":
				type = Sensor.TYPE_PRESSURE;
				break;
			case "pedometer":
				type = Sensor.TYPE_STEP_COUNTER;

				if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && activity.checkSelfPermission(
						android.Manifest.permission.ACTIVITY_RECOGNITION) != PackageManager.PERMISSION_GRANTED) {
					// 許可の結果は待たない。許可した後にもう一度始めると届く。
					activity.requestPermissions(
							new String[] {android.Manifest.permission.ACTIVITY_RECOGNITION}, ACTIVITY_REQUEST);
					throw new Unavailable(RuvoView.Service.DENIED);
				}

				break;
			default:
				throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}

		Sensor sensor = manager.getDefaultSensor(type);

		if (sensor == null) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}

		Readings readings = new Readings(name, interval);

		stop("motion." + name);
		manager.registerListener(readings, sensor, interval * 1000, handler);

		if ("deviceMotion".equals(name)) {
			for (int extra : new int[] {Sensor.TYPE_GRAVITY, Sensor.TYPE_LINEAR_ACCELERATION,
					Sensor.TYPE_GYROSCOPE}) {
				Sensor other = manager.getDefaultSensor(extra);

				if (other != null) {
					manager.registerListener(readings, other, interval * 1000, handler);
				}
			}
		}

		watching.put("motion." + name, () -> manager.unregisterListener(readings));
	}

	/** 一つの名前のセンサーの値を、指定の間隔で送る。 */
	private final class Readings implements SensorEventListener {
		private final String name;
		private final int interval;
		private final float[] gravity = new float[3];
		private final float[] user = new float[3];
		private final float[] rotation = new float[3];
		private final long started = System.currentTimeMillis();
		private long sent;
		private float base = -1;

		Readings(String name, int interval) {
			this.name = name;
			this.interval = interval;
		}

		@Override
		public void onAccuracyChanged(Sensor sensor, int accuracy) {
			// 精度の変化は値に含めない。
		}

		@Override
		public void onSensorChanged(SensorEvent event) {
			int type = event.sensor.getType();

			if ("deviceMotion".equals(name)) {
				if (type == Sensor.TYPE_GRAVITY) {
					System.arraycopy(event.values, 0, gravity, 0, 3);
					return;
				}

				if (type == Sensor.TYPE_LINEAR_ACCELERATION) {
					System.arraycopy(event.values, 0, user, 0, 3);
					return;
				}

				if (type == Sensor.TYPE_GYROSCOPE) {
					System.arraycopy(event.values, 0, rotation, 0, 3);
					return;
				}
			}

			// 端末の時刻が戻っても止まらないように、起動からの時間で間引く。
			long clock = SystemClock.elapsedRealtime();

			// OS は指定より短い間隔で届けることがある。歩数は変化のたびに送る。
			if (type != Sensor.TYPE_STEP_COUNTER && clock - sent < interval * 9 / 10) {
				return;
			}

			sent = clock;

			try {
				emit(MOTION, name, value(event, System.currentTimeMillis()));
			} catch (JSONException invalid) {
				// 有限でない値は送らない。
			}
		}

		private JSONObject value(SensorEvent event, long now) throws JSONException {
			float[] raw = event.values;

			switch (name) {
				case "accelerometer":
					// iOS と同じく、重力の向きを負にした G にする。
					return vector(raw, -1 / SensorManager.GRAVITY_EARTH);
				case "gyroscope":
				case "magnetometer":
					return vector(raw, 1);
				case "altimeter":
					float height = SensorManager.getAltitude(SensorManager.PRESSURE_STANDARD_ATMOSPHERE, raw[0]);

					if (base == -1) {
						base = height;
					}

					return new JSONObject()
							.put("relativeAltitude", height - base)
							.put("pressure", raw[0] / 10);
				case "pedometer":
					// OS の値は起動からの合計なので、始めた後の差を返す。
					if (base == -1) {
						base = raw[0];
					}

					return new JSONObject()
							.put("start", started)
							.put("end", now)
							.put("steps", (long) (raw[0] - base))
							.put("distance", JSONObject.NULL)
							.put("floorsAscended", JSONObject.NULL)
							.put("floorsDescended", JSONObject.NULL);
				default:
					return motionValue(raw);
			}
		}

		private JSONObject motionValue(float[] raw) throws JSONException {
			float[] matrix = new float[9];
			float[] angles = new float[3];

			SensorManager.getRotationMatrixFromVector(matrix, raw);
			SensorManager.getOrientation(matrix, angles);

			return new JSONObject()
					.put("attitude", new JSONObject()
							.put("roll", angles[2])
							.put("pitch", -angles[1])
							.put("yaw", -angles[0]))
					.put("gravity", vector(gravity, -1 / SensorManager.GRAVITY_EARTH))
					.put("userAcceleration", vector(user, -1 / SensorManager.GRAVITY_EARTH))
					.put("rotationRate", vector(rotation, 1))
					.put("heading", (Math.toDegrees(angles[0]) + 360) % 360);
		}
	}

	private static JSONObject vector(float[] values, float scale) throws JSONException {
		return new JSONObject()
				.put("x", values[0] * scale)
				.put("y", values[1] * scale)
				.put("z", values[2] * scale);
	}

	/** 配布版のマニフェストに CLI が書く、アイコンごとの起動の入口。 */
	private static final String DEFAULT_ICON = "dev.ruvo.shell.IconDefault";
	private static final String ICON_PREFIX = "dev.ruvo.shell.IconAlias_";

	/** 切り替えられるアイコンの名前。開発用アプリと指定のないアプリは空。 */
	private List<String> icons() throws Unavailable {
		try {
			PackageInfo info = activity.getPackageManager().getPackageInfo(activity.getPackageName(),
					PackageManager.GET_ACTIVITIES | PackageManager.MATCH_DISABLED_COMPONENTS);
			List<String> names = new ArrayList<>();

			for (ActivityInfo entry : info.activities) {
				if (entry.name.startsWith(ICON_PREFIX)) {
					names.add(entry.name.substring(ICON_PREFIX.length()));
				}
			}

			return names;
		} catch (PackageManager.NameNotFoundException missing) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}
	}

	private ComponentName component(String name) {
		return new ComponentName(activity.getPackageName(), name);
	}

	private JSONObject appIcon() throws JSONException, Unavailable {
		List<String> names = icons();
		Object current = JSONObject.NULL;

		for (String name : names) {
			if (activity.getPackageManager().getComponentEnabledSetting(component(ICON_PREFIX + name))
					== PackageManager.COMPONENT_ENABLED_STATE_ENABLED) {
				current = name;
			}
		}

		return new JSONObject().put("supported", !names.isEmpty()).put("name", current);
	}

	/** 先に新しい入口を有効にして、起動できない間を作らない。 */
	private void setAppIcon(Object value) throws Unavailable {
		// opt は省略なら Java の null、明示した null なら JSONObject.NULL を返す。
		if (value != JSONObject.NULL && !(value instanceof String)) {
			throw new Unavailable(RuvoView.Service.INVALID);
		}

		String name = value == JSONObject.NULL ? null : (String) value;
		List<String> names = icons();

		if (names.isEmpty()) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}

		if (name != null && !names.contains(name)) {
			throw new Unavailable(RuvoView.Service.INVALID);
		}

		String chosen = name == null ? DEFAULT_ICON : ICON_PREFIX + name;
		List<String> all = new ArrayList<>();

		all.add(DEFAULT_ICON);

		for (String other : names) {
			all.add(ICON_PREFIX + other);
		}

		all.remove(chosen);
		all.add(0, chosen);

		for (String entry : all) {
			activity.getPackageManager().setComponentEnabledSetting(component(entry),
					entry.equals(chosen) ? PackageManager.COMPONENT_ENABLED_STATE_ENABLED
							: PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
					PackageManager.DONT_KILL_APP);
		}
	}

	private Object system(String method, JSONObject args) throws JSONException, Unavailable {
		switch (method) {
			case "appIcon":
				return appIcon();
			case "setAppIcon":
				setAppIcon(args.opt("name"));
				return null;
			case "battery":
				return battery(activity.registerReceiver(null, new IntentFilter(Intent.ACTION_BATTERY_CHANGED)));
			case "power":
				return power();
			case "connectivity":
				return connectivity();
			case "brightness":
				return brightness();
			case "setBrightness":
				setBrightness(args);
				return null;
			case "device":
				return device();
			case "app":
				return app();
			case "openSettings":
				open(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
						Uri.fromParts("package", activity.getPackageName(), null)));
				return null;
			case "openURL":
				openUrl(args.optString("url"));
				return null;
			case "setIdleTimer":
				// Screen.keepAwake のウィンドウの指定とは別に持ち、互いに消さない。
				view.setKeepScreenOn(args.optBoolean("disabled"));
				return null;
			case "watch":
				watch(args.getString("topic"));
				return null;
			case "unwatch":
				stop("system." + args.optString("topic"));
				return null;
			default:
				throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}
	}

	/** 変化を知らせ始める。状態を表すものは、今の値も送る。 */
	private void watch(String topic) throws JSONException, Unavailable {
		String key = "system." + topic;

		if (watching.containsKey(key)) {
			return;
		}

		switch (topic) {
			case "battery":
				receive(key, Intent.ACTION_BATTERY_CHANGED, intent -> emit(SYSTEM, topic, battery(intent)));
				break;
			case "power":
				receive(key, PowerManager.ACTION_POWER_SAVE_MODE_CHANGED,
						intent -> emit(SYSTEM, topic, power()));
				emit(SYSTEM, topic, power());
				break;
			case "connectivity":
				watchNetwork(key);
				break;
			case "brightness":
				watchSetting(key, Settings.System.getUriFor(Settings.System.SCREEN_BRIGHTNESS),
						() -> emit(SYSTEM, topic, brightness()));
				break;
			case "volume":
				watchSetting(key, Settings.System.CONTENT_URI, () -> emit(SYSTEM, topic, volume()));
				break;
			case "headphones":
				watchHeadphones(key);
				break;
			case "proximity":
				watchReading(key, Sensor.TYPE_PROXIMITY, (sensor, value) -> emit(SYSTEM, topic,
						"{\"near\":" + (value < sensor.getMaximumRange()) + "}"));
				break;
			case "light":
				watchReading(key, Sensor.TYPE_LIGHT, (sensor, value) -> emit(SYSTEM, topic, value));
				break;
			case "screenshot":
				watchScreenshot(key);
				break;
			default:
				throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}
	}

	private interface Received {
		void accept(Intent intent);
	}

	private void receive(String key, String action, Received received) {
		BroadcastReceiver receiver = new BroadcastReceiver() {
			@Override
			public void onReceive(Context context, Intent intent) {
				received.accept(intent);
			}
		};

		// OS だけが送る通知なので、ほかのアプリからは受けない。
		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
			activity.registerReceiver(receiver, new IntentFilter(action), Context.RECEIVER_NOT_EXPORTED);
		} else {
			activity.registerReceiver(receiver, new IntentFilter(action));
		}

		watching.put(key, () -> activity.unregisterReceiver(receiver));
	}

	private static String battery(Intent intent) {
		if (intent == null) {
			return "{\"level\":null,\"state\":\"unknown\"}";
		}

		int level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
		int scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1);
		int status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, 0);
		String state = status == BatteryManager.BATTERY_STATUS_FULL ? "full"
				: status == BatteryManager.BATTERY_STATUS_CHARGING ? "charging"
				: status == BatteryManager.BATTERY_STATUS_UNKNOWN ? "unknown" : "unplugged";

		return "{\"level\":" + (level < 0 || scale <= 0 ? "null" : String.valueOf((double) level / scale))
				+ ",\"state\":\"" + state + "\"}";
	}

	private String power() {
		PowerManager manager = (PowerManager) activity.getSystemService(Context.POWER_SERVICE);
		String thermal = "unknown";

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
			int status = manager.getCurrentThermalStatus();

			thermal = status <= PowerManager.THERMAL_STATUS_NONE ? "nominal"
					: status <= PowerManager.THERMAL_STATUS_MODERATE ? "fair"
					: status == PowerManager.THERMAL_STATUS_SEVERE ? "serious" : "critical";
		}

		return "{\"lowPowerMode\":" + manager.isPowerSaveMode() + ",\"thermalState\":\"" + thermal + "\"}";
	}

	private JSONObject connectivity() throws JSONException {
		ConnectivityManager manager =
				(ConnectivityManager) activity.getSystemService(Context.CONNECTIVITY_SERVICE);
		Network network = manager.getActiveNetwork();

		return describe(manager, network == null ? null : manager.getNetworkCapabilities(network));
	}

	private static JSONObject describe(ConnectivityManager manager, NetworkCapabilities found)
			throws JSONException {
		JSONArray kinds = new JSONArray();

		if (found != null) {
			if (found.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) {
				kinds.put("wifi");
			}

			if (found.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) {
				kinds.put("cellular");
			}

			if (found.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) {
				kinds.put("wired");
			}
		}

		return new JSONObject()
				.put("connected", found != null
						&& found.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET))
				.put("expensive", found != null && manager.isActiveNetworkMetered())
				.put("constrained", manager.getRestrictBackgroundStatus()
						== ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED)
				.put("interfaces", kinds);
	}

	/** 初回取得の前に監視を開始し、回線の切り替え中も現在の既定回線を通知する。 */
	private void watchNetwork(String key) throws JSONException {
		ConnectivityManager manager =
				(ConnectivityManager) activity.getSystemService(Context.CONNECTIVITY_SERVICE);
		Runnable refresh = () -> {
			if (!watching.containsKey(key)) {
				return;
			}

			try {
				// 古い回線の切断通知が届いた時点ですでに別の回線を使っていることがある。
				emit(SYSTEM, "connectivity", connectivity());
			} catch (JSONException | SecurityException invalid) {
				// 状態が読めない間は直前の値を保つ。
			}
		};
		ConnectivityManager.NetworkCallback callback = new ConnectivityManager.NetworkCallback() {
			@Override
			public void onCapabilitiesChanged(Network network, NetworkCapabilities found) {
				handler.post(refresh);
			}

			@Override
			public void onLost(Network network) {
				handler.post(refresh);
			}
		};

		manager.registerDefaultNetworkCallback(callback);
		watching.put(key, () -> manager.unregisterNetworkCallback(callback));
		emit(SYSTEM, "connectivity", connectivity());
	}

	private void watchSetting(String key, android.net.Uri uri, Runnable send) {
		ContentObserver observer = new ContentObserver(handler) {
			@Override
			public void onChange(boolean self) {
				send.run();
			}
		};

		activity.getContentResolver().registerContentObserver(uri, true, observer);
		watching.put(key, () -> activity.getContentResolver().unregisterContentObserver(observer));
		send.run();
	}

	/** このアプリの画面で決めた値があればそれを、なければ端末の設定を返す。 */
	private Double brightness() {
		if (ownBrightness >= 0) {
			return (double) ownBrightness;
		}

		return Settings.System.getInt(activity.getContentResolver(),
				Settings.System.SCREEN_BRIGHTNESS, 0) / 255.0;
	}

	/** 端末全体の設定は特別な許可がいるので、このアプリの画面の明るさだけを変える。 */
	private void setBrightness(JSONObject args) throws Unavailable {
		double value = args.optDouble("value");

		if (Double.isNaN(value)) {
			throw new Unavailable(RuvoView.Service.IO);
		}

		ownBrightness = (float) Math.max(0, Math.min(1, value));
		WindowManager.LayoutParams layout = activity.getWindow().getAttributes();

		layout.screenBrightness = ownBrightness;
		activity.getWindow().setAttributes(layout);
	}

	/** 値の形は iOS の UIDevice に合わせる。 */
	private JSONObject device() throws JSONException {
		Configuration configuration = activity.getResources().getConfiguration();
		JSONArray languages = new JSONArray();

		for (int index = 0; index < configuration.getLocales().size(); index++) {
			languages.put(configuration.getLocales().get(index).toLanguageTag());
		}

		int type = configuration.uiMode & Configuration.UI_MODE_TYPE_MASK;
		String idiom = type == Configuration.UI_MODE_TYPE_TELEVISION ? "tv"
				: type == Configuration.UI_MODE_TYPE_CAR ? "unknown"
				: configuration.smallestScreenWidthDp >= 600 ? "pad" : "phone";

		return new JSONObject()
				.put("model", Build.MODEL)
				.put("modelIdentifier", Build.DEVICE)
				.put("systemName", "Android")
				.put("systemVersion", Build.VERSION.RELEASE)
				.put("idiom", idiom)
				.put("locale", Locale.getDefault().toString())
				.put("languages", languages)
				.put("timeZone", TimeZone.getDefault().getID())
				.put("isSimulator", "ranchu".equals(Build.HARDWARE) || "goldfish".equals(Build.HARDWARE));
	}

	@SuppressWarnings("deprecation")
	private JSONObject app() throws JSONException, Unavailable {
		try {
			PackageInfo info = activity.getPackageManager().getPackageInfo(activity.getPackageName(), 0);
			long build = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
					? info.getLongVersionCode() : info.versionCode;

			return new JSONObject()
					.put("identifier", activity.getPackageName())
					.put("version", info.versionName == null ? "" : info.versionName)
					.put("build", String.valueOf(build));
		} catch (PackageManager.NameNotFoundException missing) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}
	}

	/** iOS と同じ種類の URL だけを、ほかのアプリで開く。 */
	private void openUrl(String text) throws Unavailable {
		Uri uri = Uri.parse(text);
		String scheme = uri.getScheme() == null ? "" : uri.getScheme().toLowerCase(Locale.ROOT);

		if (!URL_SCHEMES.contains(scheme)) {
			throw new Unavailable(RuvoView.Service.IO);
		}

		open(new Intent(Intent.ACTION_VIEW, uri.normalizeScheme()));
	}

	/** 開けるアプリがなければ unavailable にする。 */
	private void open(Intent intent) throws Unavailable {
		try {
			activity.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
		} catch (ActivityNotFoundException | SecurityException missing) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}
	}

	private Double volume() {
		AudioManager audio = (AudioManager) activity.getSystemService(Context.AUDIO_SERVICE);

		return (double) audio.getStreamVolume(AudioManager.STREAM_MUSIC)
				/ Math.max(1, audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
	}

	private void watchHeadphones(String key) {
		AudioManager audio = (AudioManager) activity.getSystemService(Context.AUDIO_SERVICE);
		Runnable send = () -> {
			boolean connected = false;

			for (AudioDeviceInfo device : audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
				int type = device.getType();

				connected |= type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES
						|| type == AudioDeviceInfo.TYPE_WIRED_HEADSET
						|| type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP
						|| type == AudioDeviceInfo.TYPE_USB_HEADSET;
			}

			emit(SYSTEM, "headphones", "{\"connected\":" + connected + "}");
		};
		AudioDeviceCallback callback = new AudioDeviceCallback() {
			@Override
			public void onAudioDevicesAdded(AudioDeviceInfo[] added) {
				send.run();
			}

			@Override
			public void onAudioDevicesRemoved(AudioDeviceInfo[] removed) {
				send.run();
			}
		};

		// 登録した直後に、今ある装置が追加として届く。
		audio.registerAudioDeviceCallback(callback, handler);
		watching.put(key, () -> audio.unregisterAudioDeviceCallback(callback));
	}

	private interface Reading {
		void accept(Sensor sensor, float value);
	}

	private void watchReading(String key, int type, Reading reading) throws Unavailable {
		SensorManager manager = (SensorManager) activity.getSystemService(Context.SENSOR_SERVICE);
		Sensor sensor = manager.getDefaultSensor(type);

		if (sensor == null) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}

		SensorEventListener listener = new SensorEventListener() {
			@Override
			public void onSensorChanged(SensorEvent event) {
				reading.accept(event.sensor, event.values[0]);
			}

			@Override
			public void onAccuracyChanged(Sensor changed, int accuracy) {
				// 精度の変化は値に含めない。
			}
		};

		manager.registerListener(listener, sensor, SensorManager.SENSOR_DELAY_NORMAL, handler);
		watching.put(key, () -> manager.unregisterListener(listener));
	}

	/** Android 14 から、画面の撮影を知らせる公開の仕組みがある。 */
	private void watchScreenshot(String key) throws Unavailable {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
			throw new Unavailable(RuvoView.Service.UNAVAILABLE);
		}

		Activity.ScreenCaptureCallback callback = () -> emit(SYSTEM, "screenshot", null);

		activity.registerScreenCaptureCallback(activity.getMainExecutor(), callback);
		watching.put(key, () -> activity.unregisterScreenCaptureCallback(callback));
	}
}
