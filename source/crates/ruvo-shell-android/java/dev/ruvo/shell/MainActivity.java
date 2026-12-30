/**
 * アプリの始まりから終わりまでを Android から受け取る。
 *
 * 主な機能
 * - 端まで広げた画面の用意と、説明の表示
 * - ステータスバー、向き、自動消灯の設定
 * - 前面、非アクティブ、背面の切り替わりと、戻る操作、メモリ警告の通知
 * - アプリを開いたリンクと、押された通知の受け取り
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ComponentCallbacks2;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ActivityInfo;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.os.Build;
import android.os.Bundle;
import android.util.Base64;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.TextView;
import android.window.OnBackInvokedDispatcher;

import java.security.SecureRandom;

/** 画面全体を1つの RuvoView で表示する。 */
public final class MainActivity extends Activity
		implements RuvoView.StatusListener, RuvoView.ScreenListener {
	private RuvoView view;
	private TextView status;
	private boolean statusBarHidden;

	/** バーの文字の色。番号の意味は HostCallbacks.setScreen と同じ。 */
	private int statusBarContent;

	/** 画面を作る。 */
	@Override
	protected void onCreate(Bundle state) {
		// View を組み立てている間に進むよう、最初に始める。
		AppSource.prepare(this);
		super.onCreate(state);
		view = new RuvoView(this, this, this);
		status = new TextView(this);
		status.setGravity(Gravity.START);
		status.setMaxLines(6);
		status.setTextSize(14);
		int margin = Math.round(getResources().getDisplayMetrics().density * 8);

		status.setPadding(margin, margin, margin, margin);
		status.setOnApplyWindowInsetsListener((label, insets) -> {
			WindowMetrics metrics = new WindowMetrics(label, insets);

			label.setPadding(margin + (int) metrics.values[3], margin + (int) metrics.values[4],
					margin + (int) metrics.values[5], margin);
			return insets;
		});
		status.setVisibility(View.GONE);
		FrameLayout root = new FrameLayout(this);

		root.addView(view);
		root.addView(status, new FrameLayout.LayoutParams(
				FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP));
		setContentView(root);
		drawBehindBars();
		view.requestFocus();

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
			getOnBackInvokedDispatcher()
					.registerOnBackInvokedCallback(
							OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::goBack);
		}

		// 作り直された画面では、前に開いたリンクをもう一度開かない。
		if (state == null) {
			openLink(getIntent());
		}
	}

	/** 動いている間にリンクで開かれた。 */
	@Override
	protected void onNewIntent(Intent intent) {
		super.onNewIntent(intent);
		setIntent(intent);
		openLink(intent);
	}

	/** 通知を押して開くときの操作と、付けておく値の名前。 */
	static final String NOTIFICATION = "dev.ruvo.shell.NOTIFICATION";
	static final String NOTIFICATION_ID = "ruvo.id";
	static final String NOTIFICATION_LINK = "ruvo.link";
	static final String NOTIFICATION_KEY = "ruvo.key";

	/**
	 * このアプリが作った通知を見分ける値。起動用の画面はほかのアプリも開けるので、値のない依頼を断る。
	 * 端末の再起動の後も残る通知があるため、最初に使うときに作って保存する。
	 */
	static synchronized String notificationKey(Context context) {
		SharedPreferences saved = context.getSharedPreferences("ruvo.launch", Context.MODE_PRIVATE);
		String key = saved.getString(NOTIFICATION_KEY, null);

		if (key == null) {
			byte[] bytes = new byte[32];

			new SecureRandom().nextBytes(bytes);
			key = Base64.encodeToString(bytes, Base64.NO_WRAP);
			saved.edit().putString(NOTIFICATION_KEY, key).apply();
		}

		return key;
	}

	/** このアプリの通知から届いたものだけを画面に伝える。読めない値を送られても終了しない。 */
	private void openNotification(Intent intent) {
		String key;
		String id;
		String target;

		try {
			key = intent.getStringExtra(NOTIFICATION_KEY);
			id = intent.getStringExtra(NOTIFICATION_ID);
			target = intent.getStringExtra(NOTIFICATION_LINK);
		} catch (RuntimeException broken) {
			return;
		}

		if (notificationKey(this).equals(key)) {
			view.openNotification(id == null ? "" : id, target == null ? "" : target);
		}
	}

	/** リンクか通知による起動だけを画面に伝える。履歴からの再開では、済んだリンクを開き直さない。 */
	private void openLink(Intent intent) {
		if (intent == null
				|| (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) {
			return;
		}

		if (NOTIFICATION.equals(intent.getAction())) {
			openNotification(intent);
			return;
		}

		if (!Intent.ACTION_VIEW.equals(intent.getAction())) {
			return;
		}

		String link = intent.getDataString();

		if (link != null) {
			view.openLink(link);
		}
	}

	/** システムバーと切り欠きの後ろまで描く。隠れる幅は、アプリがセーフエリアとして扱う。 */
	@SuppressWarnings("deprecation")
	private void drawBehindBars() {
		Window window = getWindow();

		window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
		window.setStatusBarColor(Color.TRANSPARENT);
		window.setNavigationBarColor(Color.TRANSPARENT);

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
			WindowManager.LayoutParams attributes = window.getAttributes();

			attributes.layoutInDisplayCutoutMode =
					Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
							? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
							: WindowManager.LayoutParams
									.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
			window.setAttributes(attributes);
		}

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
			window.setDecorFitsSystemWindows(false);
		}

		updateColors();
	}

	/** 配色に合わせて、説明の色を選び、バーの上の文字を、明るい画面では暗く、暗い画面では明るくする。 */
	@SuppressWarnings("deprecation")
	private void updateColors() {
		int background = isDark() ? Color.BLACK : Color.WHITE;

		getWindow().setBackgroundDrawable(new ColorDrawable(background));
		status.setBackgroundColor(background);
		status.setTextColor(isDark() ? Color.WHITE : Color.BLACK);
		View decor = getWindow().getDecorView();

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
			int bar = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS;
			int navigation = WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
			int appearance =
					(isStatusBarTextDark() ? bar : 0) | (isDark() ? 0 : navigation);
			WindowInsetsController controller = decor.getWindowInsetsController();

			if (controller != null) {
				controller.setSystemBarsAppearance(appearance, bar | navigation);
			}

			return;
		}

		int flags =
				View.SYSTEM_UI_FLAG_LAYOUT_STABLE
						| View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
						| View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN;

		if (!isDark()) {
			flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
		}

		if (isStatusBarTextDark()) {
			flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
		}

		if (statusBarHidden) {
			flags |= View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY;
		}

		decor.setSystemUiVisibility(flags);
	}

	/** ステータスバーの文字を暗くするかを返す。 */
	private boolean isStatusBarTextDark() {
		return statusBarContent == 0 ? !isDark() : statusBarContent == 2;
	}

	/** アプリが選んだ画面の設定を反映する。 */
	@Override
	public void onScreen(boolean statusBarHidden, int statusBarContent, int orientation,
			boolean keepAwake) {
		this.statusBarHidden = statusBarHidden;
		this.statusBarContent = statusBarContent;
		updateColors();

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
			updateStatusBar();
		}

		if (keepAwake) {
			getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
		} else {
			getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
		}

		switch (orientation) {
			case 1:
				setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT);
				break;
			case 2:
				setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE);
				break;
			default:
				setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
				break;
		}
	}

	/** Android 11 以降で、ステータスバーを隠すか出す。隠している間も、端から引けば一時的に出る。 */
	private void updateStatusBar() {
		WindowInsetsController controller =
				getWindow().getDecorView().getWindowInsetsController();

		if (controller == null) {
			return;
		}

		if (statusBarHidden) {
			controller.setSystemBarsBehavior(
					WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
			controller.hide(WindowInsets.Type.statusBars());
		} else {
			controller.show(WindowInsets.Type.statusBars());
		}
	}

	/** 暗い配色かを返す。 */
	private boolean isDark() {
		int night = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;

		return night == Configuration.UI_MODE_NIGHT_YES;
	}

	/** 画面の上端に説明を出し、修正前の画面を残す。null なら消す。 */
	@Override
	public void onStatus(String message) {
		status.setText(message);
		status.setVisibility(message == null ? View.GONE : View.VISIBLE);
	}

	/** 見えるようになった。まだ操作はできない。 */
	@Override
	protected void onStart() {
		super.onStart();
		view.setLifecycle(Native.INACTIVE);
	}

	/** このビューの撮影の結果だけを引き取り、他の画面からの結果は親に返す。 */
	@Override
	protected void onActivityResult(int request, int result, Intent data) {
		if (view == null || (!view.captureResult(request, result, data)
				&& !view.serviceScreenClosed(request, result, data))) {
			super.onActivityResult(request, result, data);
		}
	}

	/** 通知や位置の許可結果を依頼したビューへ返し、無関係な結果は親に任せる。 */
	@Override
	public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
		if (view == null || !view.permissionResult(code, permissions, results)) {
			super.onRequestPermissionsResult(code, permissions, results);
		}
	}

	/** 操作できるようになった。設定画面で変わった値も読み直す。 */
	@Override
	protected void onResume() {
		super.onResume();
		view.setLifecycle(Native.ACTIVE);
		view.updateMetrics();
	}

	/** 操作できなくなる。画面分割などでは見えたままなので、描画は続ける。 */
	@Override
	protected void onPause() {
		view.setLifecycle(Native.INACTIVE);
		super.onPause();
	}

	/** 見えなくなった。 */
	@Override
	protected void onStop() {
		view.setLifecycle(Native.BACKGROUND);
		super.onStop();
	}

	/** 画面が捨てられる。通信と Engine も終わらせる。 */
	@Override
	protected void onDestroy() {
		view.shutDown();
		super.onDestroy();
	}

	/** 回転や配色の変更。Activity は作り直されない。 */
	@Override
	public void onConfigurationChanged(Configuration configuration) {
		super.onConfigurationChanged(configuration);
		updateColors();
		view.updateMetrics();
	}

	/** メモリの使用を減らすよう求められた。 */
	@Override
	public void onTrimMemory(int level) {
		super.onTrimMemory(level);
		view.trimMemory(level);
	}

	/** メモリが尽きかけている。 */
	@Override
	@SuppressWarnings("deprecation")
	public void onLowMemory() {
		super.onLowMemory();
		view.trimMemory(ComponentCallbacks2.TRIM_MEMORY_COMPLETE);
	}

	/** 戻る操作。Android 12 以前で呼ばれる。 */
	@Override
	@SuppressWarnings("deprecation")
	public void onBackPressed() {
		goBack();
	}

	/** アプリが使わなければ背面へ回す。終わらせないので、開き直しても状態が残る。 */
	private void goBack() {
		if (!view.goBack()) {
			moveTaskToBack(true);
		}
	}
}
