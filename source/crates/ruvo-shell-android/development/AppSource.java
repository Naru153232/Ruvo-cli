/** 開発用ホストでだけ、CLI がアプリ専用領域に渡した接続設定を使う。 */
package dev.ruvo.shell;

import android.content.Context;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/** 開発接続を持つホストの起動元。 */
final class AppSource {
	/** ruvo dev android が run-as で書く、アプリ専用領域のファイル。 */
	private static final String CONFIG_FILE = "ruvo-dev.json";

	/** 読み込む設定の大きさの上限。正しい設定は数百バイトに収まる。 */
	private static final int CONFIG_LIMIT = 16 * 1024;

	/** 作らせない。 */
	private AppSource() {}

	/** 開発用のアプリは接続してから届くので、先に進めることはない。 */
	static void prepare(Context context) {}

	/** 開発用のアプリは、次の更新で復旧する。 */
	static byte[] script(Context context) {
		return null;
	}

	/** 最初の画面の用意ができたところで、開発用の JNI を呼ぶ。 */
	static long create(Context context, HostCallbacks callbacks, WindowMetrics metrics, String language) {
		return Native.create(callbacks, readConfig(context), metrics.values, metrics.dark,
				metrics.reducedMotion, language);
	}

	/** 接続設定を読む。なければ null。中身と失敗の理由は記録しない。 */
	private static String readConfig(Context context) {
		File file = new File(context.getFilesDir(), CONFIG_FILE);

		if (!file.isFile() || file.length() > CONFIG_LIMIT) {
			return null;
		}

		byte[] bytes = new byte[(int) file.length()];

		try (FileInputStream input = new FileInputStream(file)) {
			int length = 0;
			int read;

			while ((read = input.read(bytes, length, bytes.length - length)) > 0) {
				length += read;
			}

			return new String(bytes, 0, length, StandardCharsets.UTF_8);
		} catch (IOException error) {
			return null;
		}
	}
}
