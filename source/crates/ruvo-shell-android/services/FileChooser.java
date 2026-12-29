/** OS の書類を選ぶ画面で一件を読み書きする。保存領域の権限は使わない。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.provider.OpenableColumns;
import android.util.Base64;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** ファイルの選択を使うアプリと開発ホストだけがコンパイルする。 */
final class FileChooser implements RuvoView.Service {
	/** src/ruvo-platform の FILE_BYTES と同じ値。 */
	private static final int MAX_BYTES = 4 * 1024 * 1024;
	private static int nextCode = 0x8000;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private final ExecutorService worker = Executors.newSingleThreadExecutor();
	private long pending;
	private int opened;
	/** 書き出す内容。読み込みのときは null。 */
	private byte[] export;

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	FileChooser(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** 書類を選ぶ画面は、すべての端末にある。 */
	@Override
	public boolean available() {
		return true;
	}

	/** JNI から戻った後に画面を開く。 */
	@Override
	public boolean start(long token, JSONObject request) {
		if (pending != 0) {
			return false;
		}

		pending = token;
		handler.post(() -> open(token, request));
		return true;
	}

	/** 開いた画面を閉じる。 */
	@Override
	public void cancel(long token) {
		if (pending != token) {
			return;
		}

		if (opened != 0) {
			activity.finishActivity(opened);
		}

		release();
	}

	/** 画面の破棄に合わせて手放す。 */
	@Override
	public void close() {
		release();
		worker.shutdown();
	}

	/** 開く種類に合わせた画面を出す。 */
	private void open(long token, JSONObject request) {
		if (pending != token) {
			return;
		}

		if (!view.hasWindowFocus() || activity.isFinishing()) {
			finish(token, RuvoView.Service.DENIED, null, null);
			return;
		}

		String name = request.optString("name");
		boolean save = request.has("data");
		Intent intent = new Intent(save
				? Intent.ACTION_CREATE_DOCUMENT
				: Intent.ACTION_OPEN_DOCUMENT)
				.addCategory(Intent.CATEGORY_OPENABLE);
		String kind = request.optString("kind");

		intent.setType(save
				? "application/octet-stream"
				: kind.equals("image") ? "image/*" : kind.equals("text") ? "text/*" : "*/*");

		if (save) {
			intent.putExtra(Intent.EXTRA_TITLE, name);
			export = Base64.decode(request.optString("data"), Base64.DEFAULT);
		}

		// 要求の番号は 16 ビットに収める。
		if (nextCode > 0xbfff) {
			nextCode = 0x8000;
		}

		opened = nextCode++;

		try {
			activity.startActivityForResult(intent, opened);
		} catch (ActivityNotFoundException missing) {
			finish(token, RuvoView.Service.UNAVAILABLE, null, null);
		}
	}

	/** 選ばれた場所を、別のスレッドで読み書きする。 */
	@Override
	public boolean receive(int request, int result, Intent data) {
		if (opened == 0 || request != opened) {
			return false;
		}

		long token = pending;
		byte[] content = export;
		Uri uri = data == null ? null : data.getData();

		opened = 0;

		if (result != Activity.RESULT_OK || uri == null) {
			finish(token, RuvoView.Service.CANCELLED, null, null);
			return true;
		}

		worker.execute(() -> transfer(token, uri, content));
		return true;
	}

	/** 内容や場所は記録せず、結果の種類だけを返す。 */
	private void transfer(long token, Uri uri, byte[] content) {
		int code = RuvoView.Service.OK;
		String name = null;
		byte[] body = null;

		try {
			if (content != null) {
				try (OutputStream output = activity.getContentResolver().openOutputStream(uri, "wt")) {
					if (output == null) {
						throw new IOException();
					}

					output.write(content);
				}
			} else {
				name = name(uri);
				body = read(uri);
				code = body == null ? RuvoView.Service.TOO_LARGE : RuvoView.Service.OK;
			}
		} catch (SecurityException denied) {
			code = RuvoView.Service.DENIED;
		} catch (IOException | RuntimeException failure) {
			code = RuvoView.Service.IO;
		}

		int answer = code;
		String head = name;
		byte[] bytes = body;

		handler.post(() -> finish(token, answer, head, bytes));
	}

	/** 提供元が教える表示名。なければ固定の名前にする。 */
	private String name(Uri uri) {
		String[] columns = {OpenableColumns.DISPLAY_NAME};

		try (Cursor cursor = activity.getContentResolver().query(uri, columns, null, null, null)) {
			if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
				return cursor.getString(0);
			}
		}

		return "file";
	}

	/** 上限まで読む。超えたら null。 */
	private byte[] read(Uri uri) throws IOException {
		try (InputStream input = activity.getContentResolver().openInputStream(uri)) {
			if (input == null) {
				throw new IOException();
			}

			ByteArrayOutputStream output = new ByteArrayOutputStream();
			byte[] buffer = new byte[16 * 1024];
			int count;

			while ((count = input.read(buffer)) >= 0) {
				if (output.size() + count > MAX_BYTES) {
					return null;
				}

				output.write(buffer, 0, count);
			}

			return output.toByteArray();
		}
	}

	/** 今の依頼の結果だけを一度返す。書き出しは DONE、読み込みは FILE。 */
	private void finish(long token, int code, String name, byte[] body) {
		if (pending != token) {
			return;
		}

		int kind = export == null ? RuvoView.Service.FILE : RuvoView.Service.DONE;

		release();
		view.serviceResult(token, code, kind, 0, name, body);
	}

	/** 待機を終える。 */
	private void release() {
		pending = 0;
		opened = 0;
		export = null;
	}
}
