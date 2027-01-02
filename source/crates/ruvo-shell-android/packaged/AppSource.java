/** 配布用 APK に含めたアプリ本体と素材を、起動時に一度だけ読み込む。 */
package dev.ruvo.shell;

import android.content.Context;
import android.content.res.AssetManager;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.FutureTask;

/** 配布用ホストの起動元。 */
final class AppSource {
	/** 端末の言語に合わせる。日本語以外では英語にする。 */
	private static String text(String japanese, String english) {
		return java.util.Locale.getDefault().getLanguage().equals("ja") ? japanese : english;
	}

	/** 次に作る画面のために読んでいるファイル。UI スレッドだけが触る。 */
	private static FutureTask<byte[][]> loading;

	/** 作らせない。 */
	private AppSource() {}

	/** 共有ライブラリとファイルの読み込み、JS の評価、フォントの検索を、UI スレッドの外で始める。 */
	static void prepare(Context context) {
		AssetManager assets = context.getAssets();
		int memoryClass = ViewDevice.memoryClass(context);
		FutureTask<byte[][]> task = new FutureTask<>(() -> {
			byte[][] files = readAll(assets);

			Native.prepareApp(files[0], files[1], memoryClass);
			return files;
		});

		loading = task;
		new Thread(task, "ruvo-start").start();
	}

	/** 先に読んだファイルを受け取る。失敗していれば読み直し、同じ理由を UI スレッドで出す。 */
	private static byte[][] take(AssetManager assets) throws IOException {
		FutureTask<byte[][]> task = loading;

		loading = null;

		if (task != null) {
			try {
				return task.get();
			} catch (InterruptedException stopped) {
				Thread.currentThread().interrupt();
			} catch (ExecutionException failed) {
				// 下で読み直す。
			}
		}

		return readAll(assets);
	}

	/** JS、素材の順に読む。 */
	private static byte[][] readAll(AssetManager assets) throws IOException {
		return new byte[][] { read(assets, "application.js"), read(assets, "resources.json") };
	}

	/** JS を起動し直すときに同じファイルを読む。読めなければ null。 */
	static byte[] script(Context context) {
		try {
			return read(context.getAssets(), "application.js");
		} catch (IOException error) {
			return null;
		}
	}

	/** ネイティブ側にバイト列を渡す。読めない場合は起動エラーを画面に返す。 */
	static long create(Context context, HostCallbacks callbacks, WindowMetrics metrics, String language) {
		try {
			byte[][] files = take(context.getAssets());

			return Native.createApp(callbacks, files[0], files[1],
					metrics.values, metrics.dark, metrics.reducedMotion, language);
		} catch (IOException error) {
			throw new IllegalStateException(text("同梱されたアプリを読み込めません。", "Cannot load the bundled app."), error);
		}
	}

	/** API 26 で使用できる読み取り方法で、ファイル末尾まで取得する。 */
	private static byte[] read(AssetManager assets, String name) throws IOException {
		try (InputStream stream = assets.open(name)) {
			// 素材は大きいことがあるので、広げ直さないよう最初に長さを取る。
			ByteArrayOutputStream result = new ByteArrayOutputStream(Math.max(stream.available(), 32));
			byte[] chunk = new byte[16384];
			int length;

			while ((length = stream.read(chunk)) != -1) {
				result.write(chunk, 0, length);
			}

			return result.toByteArray();
		}
	}
}
