// 端末のクリップボード、URL の起動、触覚の問い合わせと操作をまとめる。
package dev.ruvo.shell;

import android.app.ActivityManager;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.view.HapticFeedbackConstants;
import android.view.View;

/** 処理の間だけビューやコンテキストを借りる。 */
final class ViewDevice {
	/** 状態を持たないため、生成しない。 */
	private ViewDevice() {}

	/** Android が通常のアプリに示すヒープの目安。取得できなければ 0。 */
	static int memoryClass(Context context) {
		ActivityManager manager = context.getSystemService(ActivityManager.class);

		return manager == null ? 0 : manager.getMemoryClass();
	}

	/** クリップボードの文字列を返す。 */
	static String readClipboard(Context context) {
		ClipData clip = clipboard(context).getPrimaryClip();

		if (clip == null || clip.getItemCount() == 0) {
			return null;
		}

		CharSequence text = clip.getItemAt(0).coerceToText(context);

		return text == null ? null : text.toString();
	}

	/** 書き込みの窓口と触覚のハードウェアがあるかを調べる。 */
	@SuppressWarnings("deprecation")
	static int deviceSupport(Context context) {
		int flags = clipboard(context) != null ? 1 : 0;

		if (!DeviceFeatures.HAPTICS) {
			return flags;
		}

		Vibrator vibrator;

		if (Build.VERSION.SDK_INT >= 31) {
			VibratorManager manager = context.getSystemService(VibratorManager.class);

			vibrator = manager == null ? null : manager.getDefaultVibrator();
		} else {
			vibrator = context.getSystemService(Vibrator.class);
		}

		if (vibrator != null && vibrator.hasVibrator()) {
			flags |= 2;
		}

		return flags;
	}

	/** 検査済みの URL を開くアプリを起動する。開くアプリがなければ false。 */
	static boolean openUrl(Context context, String url) {
		try {
			Intent intent = new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url));

			intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
			context.startActivity(intent);
			return true;
		} catch (RuntimeException failure) {
			return false;
		}
	}

	/** クリップボードへ文字列を書く。テキストをログに送らない。 */
	static boolean writeClipboard(Context context, String text) {
		ClipboardManager manager = clipboard(context);

		if (manager == null) {
			return false;
		}

		try {
			manager.setPrimaryClip(ClipData.newPlainText("Ruvo", text));
			return true;
		} catch (SecurityException denied) {
			return false;
		}
	}

	/** システムとビューの触覚設定に従う。強制するフラグや直接の振動制御は使わない。 */
	static boolean impact(View view, int style) {
		if (!DeviceFeatures.HAPTICS) {
			return false;
		}

		int kind;

		switch (style) {
			case 0:
			case 3:
				kind = HapticFeedbackConstants.CLOCK_TICK;
				break;
			case 1:
				kind = HapticFeedbackConstants.VIRTUAL_KEY;
				break;
			case 2:
			case 5:
				kind = HapticFeedbackConstants.LONG_PRESS;
				break;
			// 結果を表す定数は Android 11 以降にある。古い端末では近いもので代える。
			case 4:
				kind = Build.VERSION.SDK_INT >= 30
						? HapticFeedbackConstants.CONFIRM : HapticFeedbackConstants.VIRTUAL_KEY;
				break;
			case 6:
				kind = Build.VERSION.SDK_INT >= 30
						? HapticFeedbackConstants.REJECT : HapticFeedbackConstants.LONG_PRESS;
				break;
			default:
				return false;
		}

		return view.isHapticFeedbackEnabled() && view.performHapticFeedback(kind);
	}

	/** クリップボードの窓口を返す。 */
	private static ClipboardManager clipboard(Context context) {
		return (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
	}
}
