/**
 * ウィンドウの状態を Android から集める。
 *
 * 主な機能
 * - 大きさと倍率
 * - システムバー、切り欠き、キーボードに隠れる幅
 * - 配色、文字サイズと、動きを減らす設定、高コントラスト文字の設定
 */
package dev.ruvo.shell;

import android.content.res.Configuration;
import android.graphics.Insets;
import android.os.Build;
import android.provider.Settings;
import android.view.DisplayCutout;
import android.view.View;
import android.view.WindowInsets;
import android.view.accessibility.AccessibilityManager;

/** ある時点のウィンドウの状態。 */
final class WindowMetrics {
	/** 並びは Native.create の metrics と同じ。折り目は FoldObserver が書き込む。 */
	final float[] values;

	final boolean dark;
	final boolean reducedMotion;

	/** ビューの今の状態を集める。大きさが決まる前は、幅か高さが 0 になる。 */
	WindowMetrics(View view, WindowInsets insets) {
		Configuration configuration = view.getResources().getConfiguration();
		int night = configuration.uiMode & Configuration.UI_MODE_NIGHT_MASK;

		dark = night == Configuration.UI_MODE_NIGHT_YES;
		float animation =
				Settings.Global.getFloat(
						view.getContext().getContentResolver(),
						Settings.Global.ANIMATOR_DURATION_SCALE,
						1);

		reducedMotion = animation == 0;
		values = new float[16];
		values[0] = view.getWidth();
		values[1] = view.getHeight();
		values[2] = view.getResources().getDisplayMetrics().density;
		values[8] = configuration.fontScale;
		values[9] = isHighContrast(view) ? 1 : 0;

		if (insets == null) {
			return;
		}

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
			readInsets(insets);
		} else {
			readLegacyInsets(view, insets);
		}
	}

	/**
	 * 高コントラスト文字の設定を返す。公開 API のない Android 15 以前では false。
	 *
	 * API 35 の SDK でもビルドできるように、名前で呼び出す。
	 */
	private static boolean isHighContrast(View view) {
		AccessibilityManager manager =
				view.getContext().getSystemService(AccessibilityManager.class);

		if (manager == null || Build.VERSION.SDK_INT < 36) {
			return false;
		}

		try {
			Object enabled =
					AccessibilityManager.class
							.getMethod("isHighContrastTextEnabled")
							.invoke(manager);

			return Boolean.TRUE.equals(enabled);
		} catch (ReflectiveOperationException missing) {
			return false;
		}
	}

	/** Android 11 以降の、種類ごとに分かれた値を読む。 */
	private void readInsets(WindowInsets insets) {
		int types = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
		Insets bars = insets.getInsets(types);

		setBars(bars.left, bars.top, bars.right, bars.bottom);
		values[7] = insets.getInsets(WindowInsets.Type.ime()).bottom;
	}

	/** Android 10 以前の値を読む。キーボードは、下のバーより広く隠れることで見分ける。 */
	@SuppressWarnings("deprecation")
	private void readLegacyInsets(View view, WindowInsets insets) {
		int left = insets.getStableInsetLeft();
		int top = insets.getStableInsetTop();
		int right = insets.getStableInsetRight();
		int bottom = insets.getStableInsetBottom();
		int hidden = insets.getSystemWindowInsetBottom();
		int flags = view.getRootView().getSystemUiVisibility();

		values[7] = hidden > bottom ? hidden : 0;

		// この値は隠したバーの幅も含むので、アプリが隠した上のバーを除く。
		if ((flags & View.SYSTEM_UI_FLAG_FULLSCREEN) != 0) {
			top = 0;
		}

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
			DisplayCutout cutout = insets.getDisplayCutout();

			if (cutout != null) {
				left = Math.max(left, cutout.getSafeInsetLeft());
				top = Math.max(top, cutout.getSafeInsetTop());
				right = Math.max(right, cutout.getSafeInsetRight());
				bottom = Math.max(bottom, cutout.getSafeInsetBottom());
			}
		}

		setBars(left, top, right, bottom);
	}

	/** バーと切り欠きの幅を入れる。 */
	private void setBars(int left, int top, int right, int bottom) {
		values[3] = left;
		values[4] = top;
		values[5] = right;
		values[6] = bottom;
	}
}
