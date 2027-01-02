/** 写真の選択と保存 (ruvo/photos)。androidx は使わず、保存領域の権限も求めない。 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ImageDecoder;
import android.graphics.Matrix;
import android.media.ExifInterface;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.util.Base64;
import android.webkit.MimeTypeMap;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** `ruvo/photos` を使うアプリと開発ホストだけがコンパイルする。 */
final class Photos implements RuvoView.Service {
	/** 一度に返す画像の base64 の合計の上限。iOS の実装と同じ値。 */
	private static final int TOTAL_BYTES = 2_800_000 * 4 / 3;
	/** 引数が誤っているときの番号。src/bridge/service.rs の failure と合わせる。 */
	private static final int INVALID = 8;
	private static int nextCode = 0xc000;

	private final RuvoView view;
	private final Activity activity;
	private final Handler handler;
	private final ExecutorService worker = Executors.newSingleThreadExecutor();
	private long pending;
	private int opened;
	private JSONObject options;
	/** 書類として保存するときの内容。 (Android 9 以前) */
	private byte[] export;

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	Photos(RuvoView view, Activity activity, Handler handler) {
		this.view = view;
		this.activity = activity;
		this.handler = handler;
	}

	/** 写真の選択はすべての端末にある。 */
	@Override
	public boolean available() {
		return true;
	}

	/** JNI から戻った後に処理する。 */
	@Override
	public boolean start(long token, JSONObject request) {
		if (pending != 0) {
			return false;
		}

		pending = token;
		handler.post(() -> run(token, request));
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

	/** 手続きを一つ実行する。許可はいらないので、状態はいつも authorized。 */
	private void run(long token, JSONObject request) {
		if (pending != token) {
			return;
		}

		JSONObject args;

		try {
			args = new JSONObject(request.optString("args"));
		} catch (JSONException invalid) {
			finish(token, INVALID, null);
			return;
		}

		switch (request.optString("method")) {
			case "status":
			case "requestAccess":
				finish(token, RuvoView.Service.OK, "\"authorized\"");
				break;
			case "save":
				save(token, args);
				break;
			case "pick":
				pick(token, args);
				break;
			default:
				finish(token, INVALID, null);
		}
	}

	/** OS の写真選択画面を開く。Android 12 以前は書類の選択画面で画像を選ぶ。 */
	private void pick(long token, JSONObject args) {
		int limit = Math.min(Math.max(args.optInt("limit", 1), 0), 10);
		Intent intent;

		if (Build.VERSION.SDK_INT >= 33) {
			intent = new Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*");

			// 2 枚以上のときだけ、上限を指定できる。
			if (limit != 1) {
				int max = MediaStore.getPickImagesMaxLimit();

				intent.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, limit == 0 ? max : Math.min(limit, max));
			}
		} else {
			intent = new Intent(Intent.ACTION_OPEN_DOCUMENT)
					.addCategory(Intent.CATEGORY_OPENABLE)
					.setType("image/*")
					.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, limit != 1);
		}

		options = args;
		open(token, intent);
	}

	/** 画面を開き、結果を待つ。 */
	private void open(long token, Intent intent) {
		if (!view.hasWindowFocus() || activity.isFinishing()) {
			finish(token, RuvoView.Service.DENIED, null);
			return;
		}

		if (nextCode > 0xcfff) {
			nextCode = 0xc000;
		}

		opened = nextCode++;

		try {
			activity.startActivityForResult(intent, opened);
		} catch (ActivityNotFoundException missing) {
			finish(token, RuvoView.Service.UNAVAILABLE, null);
		}
	}

	/** base64 の画像か動画を保存する。Android 9 以前は、利用者が保存先を選ぶ。 */
	private void save(long token, JSONObject args) {
		byte[] data;

		try {
			data = Base64.decode(args.optString("data"), Base64.DEFAULT);
		} catch (IllegalArgumentException broken) {
			finish(token, INVALID, null);
			return;
		}

		boolean video = "video".equals(args.optString("kind"));
		String extension = args.optString("extension", "mp4").replaceAll("[^A-Za-z0-9]", "");
		String type;

		if (video) {
			type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.toLowerCase(java.util.Locale.ROOT));

			if (type == null || !type.startsWith("video/")) {
				type = "video/mp4";
				extension = "mp4";
			}
		} else {
			BitmapFactory.Options bounds = new BitmapFactory.Options();

			bounds.inJustDecodeBounds = true;
			BitmapFactory.decodeByteArray(data, 0, data.length, bounds);
			type = bounds.outMimeType;
			extension = type == null ? null : MimeTypeMap.getSingleton().getExtensionFromMimeType(type);
		}

		if (data.length == 0 || type == null) {
			finish(token, INVALID, null);
			return;
		}

		String name = "ruvo-" + System.currentTimeMillis() + "." + (extension == null ? "img" : extension);

		if (Build.VERSION.SDK_INT < 29) {
			export = data;
			open(token, new Intent(Intent.ACTION_CREATE_DOCUMENT)
					.addCategory(Intent.CATEGORY_OPENABLE)
					.setType(type)
					.putExtra(Intent.EXTRA_TITLE, name));
			return;
		}

		String mime = type;

		worker.execute(() -> insert(token, name, mime, video, data));
	}

	/** MediaStore に書き込む。書き終わるまでは、ほかのアプリに見せない。 */
	@android.annotation.TargetApi(29)
	private void insert(long token, String name, String type, boolean video, byte[] data) {
		ContentResolver resolver = activity.getContentResolver();
		ContentValues values = new ContentValues();
		Uri collection = video
				? MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
				: MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
		Uri uri = null;

		values.put(MediaStore.MediaColumns.DISPLAY_NAME, name);
		values.put(MediaStore.MediaColumns.MIME_TYPE, type);
		values.put(MediaStore.MediaColumns.IS_PENDING, 1);

		try {
			uri = resolver.insert(collection, values);

			if (uri == null) {
				throw new IOException();
			}

			write(uri, data);
			values.clear();
			values.put(MediaStore.MediaColumns.IS_PENDING, 0);
			resolver.update(uri, values, null, null);
			saved(token, uri.toString());
		} catch (IOException | RuntimeException failure) {
			if (uri != null) {
				try {
					resolver.delete(uri, null, null);
				} catch (RuntimeException ignored) {
					// 後始末の失敗でアプリを落とさず、最初の失敗を返す。
				}
			}

			int code = failure instanceof SecurityException ? RuvoView.Service.DENIED : RuvoView.Service.IO;

			handler.post(() -> finish(token, code, null));
		}
	}

	/** 開いた書き込み先に中身を書く。 */
	private void write(Uri uri, byte[] data) throws IOException {
		try (OutputStream output = activity.getContentResolver().openOutputStream(uri)) {
			if (output == null) {
				throw new IOException();
			}

			output.write(data);
		}
	}

	/** 保存の結果を `{ id }` にして返す。 */
	private void saved(long token, String id) {
		String result = "{\"id\":" + JSONObject.quote(id) + "}";

		handler.post(() -> finish(token, RuvoView.Service.OK, result));
	}

	/** 選ばれた画像の変換か、保存先への書き込みを、別のスレッドで行う。 */
	@Override
	public boolean receive(int request, int result, Intent data) {
		if (opened == 0 || request != opened) {
			return false;
		}

		long token = pending;
		byte[] content = export;
		JSONObject args = options;
		List<Uri> uris = new ArrayList<>();

		opened = 0;

		if (data != null) {
			ClipData clip = data.getClipData();

			if (clip != null) {
				for (int index = 0; index < clip.getItemCount(); index++) {
					uris.add(clip.getItemAt(index).getUri());
				}
			} else if (data.getData() != null) {
				uris.add(data.getData());
			}
		}

		if (result != Activity.RESULT_OK || uris.isEmpty()) {
			finish(token, RuvoView.Service.CANCELLED, null);
			return true;
		}

		worker.execute(() -> {
			if (content != null) {
				try {
					write(uris.get(0), content);
					saved(token, uris.get(0).toString());
				} catch (IOException | RuntimeException failure) {
					handler.post(() -> finish(token, RuvoView.Service.IO, null));
				}
			} else {
				convert(token, uris, args);
			}
		});
		return true;
	}

	/** 選ばれた画像を JPEG にして返す。合計が上限を超えたら too_large。 */
	private void convert(long token, List<Uri> uris, JSONObject args) {
		int count = Math.min(Math.max(args.optInt("limit", 1), 0), 10);
		int limit = (int) Math.min(Math.max(args.optDouble("maxDimension", 2048), 64), 4096);
		int quality = (int) Math.round(Math.min(Math.max(args.optDouble("quality", 0.85), 0.1), 1) * 100);
		int code = RuvoView.Service.OK;
		JSONArray photos = new JSONArray();
		int total = 0;

		try {
			for (int index = 0; index < uris.size() && (count == 0 || index < count); index++) {
				JSONObject photo = photo(uris.get(index), limit, quality);

				total += photo.getString("data").length();

				if (total > TOTAL_BYTES) {
					code = RuvoView.Service.TOO_LARGE;
					break;
				}

				photos.put(photo);
			}
		} catch (SecurityException denied) {
			code = RuvoView.Service.DENIED;
		} catch (ImageDecoder.DecodeException broken) {
			code = RuvoView.Service.CORRUPT;
		} catch (IOException | JSONException | RuntimeException failure) {
			code = RuvoView.Service.IO;
		} catch (OutOfMemoryError tooLarge) {
			code = RuvoView.Service.TOO_LARGE;
		}

		int answer = code;
		String body = answer == RuvoView.Service.OK ? photos.toString() : null;

		handler.post(() -> finish(token, answer, body));
	}

	/** 一枚を読み、向きを直して縮め、JPEG の base64 にする。 */
	private JSONObject photo(Uri uri, int limit, int quality) throws IOException, JSONException {
		int[] original = new int[2];
		Bitmap bitmap = Build.VERSION.SDK_INT >= 28
				? decode(uri, limit, original)
				: decodeOld(uri, limit, original);
		// JPEG は透明を持てないので、白の上に重ねる。
		Bitmap opaque = Bitmap.createBitmap(bitmap.getWidth(), bitmap.getHeight(), Bitmap.Config.ARGB_8888);
		Canvas canvas = new Canvas(opaque);
		ByteArrayOutputStream output = new ByteArrayOutputStream();

		canvas.drawColor(Color.WHITE);
		canvas.drawBitmap(bitmap, 0, 0, null);
		bitmap.recycle();

		if (!opaque.compress(Bitmap.CompressFormat.JPEG, quality, output)) {
			throw new IOException();
		}

		opaque.recycle();
		return new JSONObject()
				.put("name", name(uri))
				.put("type", "image/jpeg")
				.put("originalWidth", original[0])
				.put("originalHeight", original[1])
				.put("data", new String(Base64.encode(output.toByteArray(), Base64.NO_WRAP), StandardCharsets.US_ASCII));
	}

	/** Android 9 以降は、向きの反映と縮小を ImageDecoder に任せる。 */
	@android.annotation.TargetApi(28)
	private Bitmap decode(Uri uri, int limit, int[] original) throws IOException {
		ImageDecoder.Source source = ImageDecoder.createSource(activity.getContentResolver(), uri);

		return ImageDecoder.decodeBitmap(source, (decoder, info, ignored) -> {
			int width = info.getSize().getWidth();
			int height = info.getSize().getHeight();
			double scale = Math.min(1.0, (double) limit / Math.max(width, height));

			original[0] = width;
			original[1] = height;
			decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
			decoder.setTargetSize(Math.max(1, (int) Math.round(width * scale)),
					Math.max(1, (int) Math.round(height * scale)));
		});
	}

	/** Android 8 は、大まかに縮めて展開した後、EXIF の向きと大きさを合わせる。 */
	private Bitmap decodeOld(Uri uri, int limit, int[] original) throws IOException {
		BitmapFactory.Options options = new BitmapFactory.Options();
		int orientation = ExifInterface.ORIENTATION_NORMAL;

		options.inJustDecodeBounds = true;

		try (InputStream input = input(uri)) {
			BitmapFactory.decodeStream(input, null, options);
		}

		try (InputStream input = input(uri)) {
			orientation = new ExifInterface(input).getAttributeInt(
					ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL);
		} catch (IOException unreadable) {
			// EXIF のない形式は、向きを変えない。
		}

		boolean turned = orientation >= ExifInterface.ORIENTATION_TRANSPOSE;

		original[0] = turned ? options.outHeight : options.outWidth;
		original[1] = turned ? options.outWidth : options.outHeight;
		int longest = Math.max(options.outWidth, options.outHeight);

		options.inJustDecodeBounds = false;
		options.inSampleSize = 1;

		while (longest / (options.inSampleSize * 2) >= limit) {
			options.inSampleSize *= 2;
		}

		Bitmap bitmap;

		try (InputStream input = input(uri)) {
			bitmap = BitmapFactory.decodeStream(input, null, options);
		}

		if (bitmap == null) {
			throw new IOException();
		}

		Matrix matrix = new Matrix();
		float scale = Math.min(1f, (float) limit / Math.max(bitmap.getWidth(), bitmap.getHeight()));

		matrix.postScale(scale, scale);

		switch (orientation) {
			case ExifInterface.ORIENTATION_FLIP_HORIZONTAL:
				matrix.postScale(-1, 1);
				break;
			case ExifInterface.ORIENTATION_ROTATE_180:
				matrix.postRotate(180);
				break;
			case ExifInterface.ORIENTATION_FLIP_VERTICAL:
				matrix.postScale(1, -1);
				break;
			case ExifInterface.ORIENTATION_TRANSPOSE:
				matrix.postRotate(90);
				matrix.postScale(-1, 1);
				break;
			case ExifInterface.ORIENTATION_ROTATE_90:
				matrix.postRotate(90);
				break;
			case ExifInterface.ORIENTATION_TRANSVERSE:
				matrix.postRotate(270);
				matrix.postScale(-1, 1);
				break;
			case ExifInterface.ORIENTATION_ROTATE_270:
				matrix.postRotate(270);
				break;
			default:
				break;
		}

		return Bitmap.createBitmap(bitmap, 0, 0, bitmap.getWidth(), bitmap.getHeight(), matrix, true);
	}

	/** 中身を読む流れを開く。 */
	private InputStream input(Uri uri) throws IOException {
		InputStream input = activity.getContentResolver().openInputStream(uri);

		if (input == null) {
			throw new IOException();
		}

		return input;
	}

	/** 提供元が教える表示名から、拡張子を除く。 */
	private String name(Uri uri) {
		String[] columns = {OpenableColumns.DISPLAY_NAME};

		try (Cursor cursor = activity.getContentResolver().query(uri, columns, null, null, null)) {
			if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
				String name = cursor.getString(0);
				int dot = name.lastIndexOf('.');

				return dot > 0 ? name.substring(0, dot) : name;
			}
		}

		return "image";
	}

	/** 今の依頼の結果だけを一度返す。json は成功したときの値。 */
	private void finish(long token, int code, String json) {
		if (pending != token) {
			return;
		}

		release();
		view.serviceResult(token, code, RuvoView.Service.JSON, 0, null,
				json == null ? null : json.getBytes(StandardCharsets.UTF_8));
	}

	/** 次の依頼を受け付けられるようにする。 */
	private void release() {
		pending = 0;
		opened = 0;
		options = null;
		export = null;
	}
}
