/** OS の生体認証の画面を一度だけ開く。指紋や顔の情報は受け取らない。 */
package dev.ruvo.shell;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.hardware.biometrics.BiometricManager;
import android.hardware.biometrics.BiometricPrompt;
import android.os.Build;
import android.os.CancellationSignal;
import android.os.Handler;

import org.json.JSONObject;

import java.util.concurrent.Executor;

/** 生体認証を使うアプリと開発ホストだけがコンパイルする。Android 10 以降で使える。 */
final class BiometricCheck implements RuvoView.Service {
	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private long pending;
	private CancellationSignal signal;

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	BiometricCheck(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** 画面を出さずに、登録済みの生体情報があるかを調べる。 */
	@Override
	@SuppressWarnings("deprecation")
	@SuppressLint("MissingPermission")
	public boolean available() {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
			return false;
		}

		BiometricManager manager = activity.getSystemService(BiometricManager.class);

		if (manager == null) {
			return false;
		}

		int state = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
				? manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_WEAK)
				: manager.canAuthenticate();

		return state == BiometricManager.BIOMETRIC_SUCCESS;
	}

	/** JNI から戻った後に画面を開く。 */
	@Override
	public boolean start(long token, JSONObject request) {
		String reason = request.optString("reason");

		if (pending != 0 || !available()) {
			return false;
		}

		pending = token;
		handler.post(() -> show(token, reason));
		return true;
	}

	/** 開いた画面を閉じる。 */
	@Override
	public void cancel(long token) {
		if (pending == token) {
			close();
		}
	}

	/** 画面の破棄に合わせて閉じる。結果は返さない。 */
	@Override
	public void close() {
		pending = 0;

		if (signal != null) {
			signal.cancel();
			signal = null;
		}
	}

	/** 取り消しのボタンだけを持つ画面を出す。 */
	@SuppressLint("MissingPermission")
	private void show(long token, String reason) {
		if (pending != token || Build.VERSION.SDK_INT < Build.VERSION_CODES.P) {
			return;
		}

		Executor main = handler::post;
		BiometricPrompt prompt = new BiometricPrompt.Builder(activity)
				.setTitle(reason)
				.setNegativeButton(activity.getString(android.R.string.cancel), main,
						(dialog, which) -> finish(token, RuvoView.Service.CANCELLED))
				.build();

		signal = new CancellationSignal();

		try {
			prompt.authenticate(signal, main, new BiometricPrompt.AuthenticationCallback() {
				/** 本人と確かめられた。 */
				@Override
				public void onAuthenticationSucceeded(BiometricPrompt.AuthenticationResult result) {
					finish(token, RuvoView.Service.OK);
				}

				/** 画面が閉じた理由を固定の種類に直す。一回の読み取り失敗では呼ばれない。 */
				@Override
				public void onAuthenticationError(int code, CharSequence message) {
					finish(token, reason(code));
				}
			});
		} catch (RuntimeException failure) {
			finish(token, RuvoView.Service.IO);
		}
	}

	/** OS の番号を共通の理由にする。 */
	private static int reason(int code) {
		switch (code) {
			case BiometricPrompt.BIOMETRIC_ERROR_CANCELED:
			case BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED:
			case BiometricPrompt.BIOMETRIC_ERROR_TIMEOUT:
				return RuvoView.Service.CANCELLED;
			case BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT:
			case BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT:
				return RuvoView.Service.DENIED;
			case BiometricPrompt.BIOMETRIC_ERROR_HW_NOT_PRESENT:
			case BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE:
			case BiometricPrompt.BIOMETRIC_ERROR_NO_BIOMETRICS:
				return RuvoView.Service.UNAVAILABLE;
			default:
				return RuvoView.Service.IO;
		}
	}

	/** 今の依頼の結果だけを一度返す。 */
	private void finish(long token, int code) {
		if (pending != token) {
			return;
		}

		pending = 0;
		signal = null;
		view.serviceResult(token, code, RuvoView.Service.DONE, 0, null, null);
	}
}
