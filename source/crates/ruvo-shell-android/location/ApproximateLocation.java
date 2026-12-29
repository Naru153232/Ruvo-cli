/**
 * アプリ専用の同梱版で、利用者の操作から概算の位置を一度だけ求める。
 * 作成、許可の確認、応答、停止はすべて Activity の UI スレッドで行う。
 */
package dev.ruvo.shell;

import android.Manifest;
import android.app.Activity;
import android.content.pm.PackageManager;
import android.location.Location;
import android.location.LocationManager;
import android.os.Build;
import android.os.CancellationSignal;
import android.os.Handler;

/** このビューが前面にある間だけ、未完了の要求を一件持つ。 */
final class ApproximateLocation implements RuvoView.Positioning {
	private static final String COARSE = Manifest.permission.ACCESS_COARSE_LOCATION;
	private static final int REQUEST = 0x5613;
	private static final int OK = 0;
	private static final int CANCELLED = 1;
	private static final int DENIED = 2;
	private static final int UNAVAILABLE = 3;
	private static final int TIMEOUT = 4;
	private static final int FAILED = 5;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private long pending;
	private long asking;
	private boolean denied;
	private boolean authorized;
	private CancellationSignal signal;
	private Runnable expiry;

	/** 起動時には OS の権限の確認も測位も行わない。 */
	ApproximateLocation(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** キャンセルに対応した一回取得を提供する OS に限定する。 */
	@Override
	public boolean available() {
		return Build.VERSION.SDK_INT >= 30 && activity.getSystemService(LocationManager.class) != null;
	}

	/** OS の設定を優先し、不明な状態を許可済みと扱わない。 */
	@Override
	public int permission() {
		try {
			if (granted()) {
				return 1;
			}

			return denied || activity.shouldShowRequestPermissionRationale(COARSE) ? 2 : 0;
		} catch (RuntimeException error) {
			return 3;
		}
	}

	/** 照会後に設定が変更されても、取得時と完了時に許可を確認する。 */
	private boolean granted() {
		return activity.checkSelfPermission(COARSE) == PackageManager.PERMISSION_GRANTED;
	}

	/** JNI の呼び出しから戻った後に操作を開始する。前の許可画面とは重ねない。 */
	@Override
	public boolean start(long token) {
		if (token <= 0 || pending != 0 || asking != 0) {
			return false;
		}

		pending = token;

		if (handler.post(() -> begin(token))) {
			return true;
		}

		pending = 0;
		return false;
	}

	/** 画面が切り替わった後の予約から端末の許可画面を開かない。 */
	private void begin(long token) {
		if (pending != token) {
			return;
		}

		try {
			if (!view.activeForLocation()) {
				finish(token, CANCELLED, null);
			} else if (!granted()) {
				asking = token;
				activity.requestPermissions(new String[] { COARSE }, REQUEST);
			} else {
				measure(token);
			}
		} catch (RuntimeException error) {
			asking = 0;
			finish(token, error instanceof SecurityException ? DENIED : FAILED, null);
		}
	}

	/** 他の要求や中止済みの許可画面の結果から、新しい測位を始めない。 */
	@Override
	public boolean receive(int code, String[] permissions, int[] results) {
		if (code != REQUEST || asking == 0) {
			return false;
		}

		long token = asking;

		asking = 0;

		if (pending != token) {
			return true;
		}

		try {
			if (results.length == 0) {
				finish(token, CANCELLED, null);
			} else if (permissions.length != 1 || !COARSE.equals(permissions[0]) || results.length != 1) {
				finish(token, FAILED, null);
			} else if (results[0] != PackageManager.PERMISSION_GRANTED || !granted()) {
				denied = true;
				finish(token, DENIED, null);
			} else {
				denied = false;
				authorized = true;
				resume();
			}
		} catch (RuntimeException error) {
			finish(token, FAILED, null);
		}

		return true;
	}

	/** 許可後に画面とフォーカスが両方戻ったら、同じ番号の依頼を一回だけ進める。 */
	@Override
	public void resume() {
		if (!authorized || !view.activeForLocation()) {
			return;
		}

		authorized = false;
		measure(pending);
	}

	/** 有効な測位元を一つ選び、新しい測位を一回だけ依頼する。 */
	private void measure(long token) {
		if (token <= 0 || token != pending) {
			return;
		}

		try {
			if (!granted()) {
				finish(token, DENIED, null);
				return;
			}

			LocationManager manager = activity.getSystemService(LocationManager.class);

			if (manager == null || !manager.isLocationEnabled()) {
				finish(token, UNAVAILABLE, null);
				return;
			}

			String provider = LocationManager.NETWORK_PROVIDER;

			if (Build.VERSION.SDK_INT >= 31 && manager.isProviderEnabled(LocationManager.FUSED_PROVIDER)) {
				provider = LocationManager.FUSED_PROVIDER;
			}

			if (!manager.isProviderEnabled(provider)) {
				finish(token, UNAVAILABLE, null);
				return;
			}

			signal = new CancellationSignal();
			expiry = () -> finish(token, TIMEOUT, null);
			handler.postDelayed(expiry, 15000);
			manager.getCurrentLocation(provider, signal, activity.getMainExecutor(),
					fix -> received(token, fix));
		} catch (SecurityException rejected) {
			finish(token, DENIED, null);
		} catch (IllegalArgumentException missing) {
			finish(token, UNAVAILABLE, null);
		} catch (RuntimeException error) {
			finish(token, FAILED, null);
		}
	}

	/** 失効した要求の座標を読まず、水平精度を持つ一件だけを渡す。 */
	private void received(long token, Location fix) {
		if (pending != token) {
			return;
		}

		try {
			if (!view.activeForLocation()) {
				finish(token, CANCELLED, null);
			} else if (!granted()) {
				finish(token, DENIED, null);
			} else if (fix == null || !fix.hasAccuracy()) {
				finish(token, UNAVAILABLE, null);
			} else {
				finish(token, OK, fix);
			}
		} catch (RuntimeException error) {
			finish(token, FAILED, null);
		}
	}

	/** 停止処理からの応答があっても再入しないように、先に待機中の番号を解放する。 */
	@Override
	public void cancel(long token) {
		if (token <= 0 || pending != token) {
			return;
		}

		pending = 0;
		authorized = false;

		if (expiry != null) {
			handler.removeCallbacks(expiry);
		}

		expiry = null;
		CancellationSignal stop = signal;

		signal = null;

		if (stop != null) {
			try {
				stop.cancel();
			} catch (RuntimeException error) {
				// OS 側で中止に失敗しても、遅れて届く応答は上で無効にした番号に属する。
			}
		}
	}

	/** エラー時は端末の測定値も OS のメッセージも外に出さない。 */
	private void finish(long token, int code, Location fix) {
		if (pending != token || token <= 0) {
			return;
		}

		cancel(token);

		if (view.hostId() == 0) {
			return;
		}

		if (code == OK && fix != null) {
			Native.locationResult(view.hostId(), token, code, fix.getLatitude(), fix.getLongitude(),
					fix.getAccuracy(), fix.getTime());
		} else {
			Native.locationResult(view.hostId(), token, code, 0, 0, 0, 0);
		}

		view.flush();
	}

	/** 画面の終了時は待機と測位を止め、OS から遅れて届く許可応答も忘れる。 */
	@Override
	public void close() {
		cancel(pending);
		asking = 0;
	}
}
