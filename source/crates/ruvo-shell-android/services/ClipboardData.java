/** クリップボードの文字列と画像を扱う。内容は記録しない。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.Handler;
import android.util.Base64;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.HashSet;
import java.util.Set;

/** クリップボードの読み取りを使うアプリと開発ホストだけがコンパイルする。 */
final class ClipboardData implements RuvoView.Service {
	/** src/ruvo-platform の FILE_BYTES と同じ値。 */
	private static final int MAX_BYTES = 4 * 1024 * 1024;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private final Set<Long> pending = new HashSet<>();

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	ClipboardData(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** クリップボードの窓口があるかを返す。 */
	@Override
	public boolean available() {
		return manager() != null;
	}

	/** JNI から戻った後に処理する。 */
	@Override
	public boolean start(long token, JSONObject request) {
		pending.add(token);
		handler.post(() -> run(token, request));
		return true;
	}

	/** 結果を受け取らないようにする。 */
	@Override
	public void cancel(long token) {
		pending.remove(token);
	}

	/** 画面の破棄に合わせて手放す。 */
	@Override
	public void close() {
		pending.clear();
	}

	/** 端末のクリップボード。 */
	private ClipboardManager manager() {
		return (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
	}

	/** 一件を処理して結果を返す。前面でなければ OS が読ませない。 */
	private void run(long token, JSONObject request) {
		if (!pending.remove(token)) {
			return;
		}

		int code = RuvoView.Service.OK;
		int kind = RuvoView.Service.DONE;
		byte[] body = null;

		try {
			ClipData clip;

			switch (request.optString("op")) {
				case "text":
					kind = RuvoView.Service.CLIPBOARD_TEXT;
					clip = manager().getPrimaryClip();
					CharSequence text = clip == null || clip.getItemCount() == 0
							? null
							: clip.getItemAt(0).getText();

					body = text == null ? null : text.toString().getBytes(StandardCharsets.UTF_8);
					break;
				case "image":
					kind = RuvoView.Service.CLIPBOARD_IMAGE;
					clip = manager().getPrimaryClip();
					body = clip == null || clip.getItemCount() == 0
							? null
							: png(clip.getItemAt(0).getUri());
					break;
				default:
					write(Base64.decode(request.optString("data"), Base64.DEFAULT));
			}

			if (body != null && body.length > MAX_BYTES) {
				code = RuvoView.Service.TOO_LARGE;
				body = null;
			}
		} catch (SecurityException denied) {
			code = RuvoView.Service.DENIED;
		} catch (IOException | RuntimeException failure) {
			code = RuvoView.Service.IO;
		}

		view.serviceResult(token, code, kind, 0, null, body);
	}

	/** 画像でなければ null。提供元の形式に関係なく PNG に直す。 */
	private byte[] png(Uri uri) throws IOException {
		if (uri == null) {
			return null;
		}

		String type = activity.getContentResolver().getType(uri);

		if (type == null || !type.startsWith("image/")) {
			return null;
		}

		BitmapFactory.Options bounds = new BitmapFactory.Options();

		bounds.inJustDecodeBounds = true;

		try (InputStream input = activity.getContentResolver().openInputStream(uri)) {
			BitmapFactory.decodeStream(input, null, bounds);
		}

		// 復号すると大きくなる画像は、メモリを確保する前に断る。
		if ((long) bounds.outWidth * bounds.outHeight > 16_000_000L) {
			return new byte[MAX_BYTES + 1];
		}

		try (InputStream input = activity.getContentResolver().openInputStream(uri)) {
			Bitmap bitmap = BitmapFactory.decodeStream(input);

			if (bitmap == null) {
				return null;
			}

			ByteArrayOutputStream output = new ByteArrayOutputStream();

			bitmap.compress(Bitmap.CompressFormat.PNG, 100, output);
			bitmap.recycle();
			return output.toByteArray();
		}
	}

	/** 画像は URI で渡すので、アプリの一時領域に置いて ClipImageProvider から読ませる。 */
	private void write(byte[] data) throws IOException {
		File file = ClipImageProvider.file(activity);

		// 別のファイルに書き終えてから差し替え、貼り付け先に書きかけの画像を読ませない。
		File next = new File(file.getParentFile(), file.getName() + ".next");

		try {
			try (OutputStream output = new FileOutputStream(next)) {
				output.write(data);
			}

			Files.move(next.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE);
		} finally {
			// 差し替えた後は存在しない。失敗したときだけ書きかけを消す。
			next.delete();
		}

		Uri uri = Uri.parse("content://" + activity.getPackageName() + ".clipboard/image.png");

		manager().setPrimaryClip(ClipData.newUri(activity.getContentResolver(), "image", uri));
	}
}
