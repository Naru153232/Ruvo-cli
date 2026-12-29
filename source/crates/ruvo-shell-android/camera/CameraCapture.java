/** OS の撮影画面を開き、結果に含まれる小さなビットマップだけを受け取る。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.os.Build;
import android.os.Handler;
import android.provider.MediaStore;

import java.nio.ByteBuffer;

/** Activity の UI スレッド専用。撮影機能を選択した同梱版と開発ホストだけで使う。 */
final class CameraCapture implements RuvoView.Camera {
	private static final int OK = 0;
	private static final int CANCELLED = 1;
	private static final int DENIED = 2;
	private static final int UNAVAILABLE = 3;
	private static final int TOO_LARGE = 4;
	private static final int CORRUPT = 5;
	private static final int FAILED = 6;
	private static final int MAX_SIDE = 640;
	private static int nextCode = 0x6000;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private long pending;
	private int opened;

	/** 同じビューの要求を一件だけ所有する。画面の終了とともに参照を手放す。 */
	CameraCapture(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** アプリ一覧を取得せず端末の機能を確認する。撮影アプリがない場合は開始時に判定する。 */
	@Override
	public boolean available() {
		return activity.getPackageManager().hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY);
	}

	/** JNI 内で同じホストを呼び返さないよう、次のイベントまで待つ。 */
	@Override
	public boolean start(long token) {
		if (pending != 0 || opened != 0 || token <= 0) {
			return false;
		}

		pending = token;

		if (handler.post(() -> launch(token))) {
			return true;
		}

		pending = 0;
		return false;
	}

	/** 起動済みの撮影画面は利用者が閉じるまで再利用しない。 */
	@Override
	public void cancel(long token) {
		if (pending == token) {
			pending = 0;
		}
	}

	/** 出力先、ファイルへの権限、追加データを付けず、システムの画面からの応答を待つ。 */
	private void launch(long token) {
		if (pending != token || view.hostId() == 0) {
			return;
		}

		if (!view.isAttachedToWindow() || !view.hasWindowFocus() || activity.isFinishing()) {
			finish(token, DENIED, 0, 0, null);
			return;
		}

		if (nextCode > 0x7fff) {
			nextCode = 0x6000;
		}

		opened = nextCode++;
		int error;

		try {
			activity.startActivityForResult(new Intent(MediaStore.ACTION_IMAGE_CAPTURE), opened);
			return;
		} catch (ActivityNotFoundException unavailable) {
			error = UNAVAILABLE;
		} catch (SecurityException rejected) {
			error = DENIED;
		} catch (RuntimeException failure) {
			error = FAILED;
		}

		opened = 0;
		finish(token, error, 0, 0, null);
	}

	/** 読み出すのは Bitmap 一つだけ。返答に含まれる URI やファイルを開かない。 */
	@SuppressWarnings("deprecation")
	private static Bitmap thumbnail(Intent data) {
		if (data == null) {
			return null;
		}

		if (Build.VERSION.SDK_INT >= 33) {
			return data.getParcelableExtra("data", Bitmap.class);
		}

		Object value = data.getParcelableExtra("data");

		return value instanceof Bitmap ? (Bitmap) value : null;
	}

	/** 応答が別の依頼に移らないように番号を消費し、中止後なら中身を開かずに破棄する。 */
	@Override
	public boolean receive(int request, int result, Intent data) {
		if (opened == 0 || request != opened) {
			return false;
		}

		opened = 0;
		long token = pending;

		if (token == 0 || view.hostId() == 0) {
			return true;
		}

		if (result != Activity.RESULT_OK) {
			finish(token, result == Activity.RESULT_CANCELED ? CANCELLED : FAILED, 0, 0, null);
			return true;
		}

		int code = CORRUPT;
		int width = 0;
		int height = 0;
		byte[] bytes = null;

		try {
			Bitmap image = thumbnail(data);

			if (image != null && !image.isRecycled()) {
				int w = image.getWidth();
				int h = image.getHeight();

				if (w > 4096 || h > 4096 || (long) w * h > 4_194_304) {
					code = TOO_LARGE;
				} else if (w > 0 && h > 0) {
					double scale = Math.min(1.0, (double) MAX_SIDE / Math.max(w, h));

					width = Math.max(1, (int) Math.round(w * scale));
					height = Math.max(1, (int) Math.round(h * scale));
					bytes = pixels(image, width, height);
					code = OK;
				}
			}
		} catch (RuntimeException invalid) {
			code = CORRUPT;
		}

		finish(token, code, width, height, bytes);
		return true;
	}

	/** OS の画像を借りて縮小し、位置情報などを含まない乗算済み RGBA8 の配列だけを作る。 */
	private static byte[] pixels(Bitmap input, int width, int height) {
		Bitmap target = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
		Bitmap software = null;

		try {
			if (input.getConfig() == Bitmap.Config.HARDWARE) {
				software = input.copy(Bitmap.Config.ARGB_8888, false);

				if (software == null) {
					throw new IllegalArgumentException();
				}

				input = software;
			}

			new Canvas(target).drawBitmap(input, null, new Rect(0, 0, width, height),
					new Paint(Paint.FILTER_BITMAP_FLAG));

			if (target.getRowBytes() != width * 4) {
				throw new IllegalArgumentException();
			}

			byte[] bytes = new byte[width * height * 4];

			target.copyPixelsToBuffer(ByteBuffer.wrap(bytes));
			return bytes;
		} finally {
			target.recycle();

			if (software != null) {
				software.recycle();
			}
		}
	}

	/** 完了後にスクリプトから新しい撮影が始まっても前の結果は再利用しない。 */
	private void finish(long token, int code, int width, int height, byte[] bytes) {
		if (pending != token || view.hostId() == 0) {
			return;
		}

		pending = 0;
		Native.captureResult(view.hostId(), token, code, width, height, bytes);
		view.flush();
	}
}
