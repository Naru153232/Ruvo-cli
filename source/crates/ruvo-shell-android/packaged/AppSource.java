/** 配布用 APK に含めたアプリ本体と素材を、起動時に一度だけ読み込む。 */
package dev.ruvo.shell;

import android.content.Context;
import android.content.res.AssetManager;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;

/** 配布用ホストの起動元。 */
final class AppSource {
	/** 端末の言語に合わせる。日本語以外では英語にする。 */
	private static String text(String japanese, String english) {
		return java.util.Locale.getDefault().getLanguage().equals("ja") ? japanese : english;
	}

	/** 作らせない。 */
	private AppSource() {}

	/** ネイティブ側にバイト列を渡す。読めない場合は起動エラーを画面に返す。 */
	static long create(Context context, HostCallbacks callbacks, WindowMetrics metrics, String language) {
		try {
			AssetManager assets = context.getAssets();

			return Native.createApp(callbacks, read(assets, "application.js"), read(assets, "resources.json"),
					metrics.values, metrics.dark, metrics.reducedMotion, language);
		} catch (IOException error) {
			throw new IllegalStateException(text("同梱されたアプリを読み込めません。", "Cannot load the bundled app."), error);
		}
	}

	/** API 26 で使用できる読み取り方法で、ファイル末尾まで取得する。 */
	private static byte[] read(AssetManager assets, String name) throws IOException {
		try (InputStream stream = assets.open(name)) {
			ByteArrayOutputStream result = new ByteArrayOutputStream();
			byte[] chunk = new byte[16384];
			int length;

			while ((length = stream.read(chunk)) != -1) {
				result.write(chunk, 0, length);
			}

			return result.toByteArray();
		}
	}
}
