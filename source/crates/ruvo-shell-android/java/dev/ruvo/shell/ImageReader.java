/**
 * 画像ファイルを、Rust 側が描ける画素に直す。
 *
 * 主な機能
 * - OS が対応する形式（PNG、JPEG、WebP など）の読み込み
 * - メモリを使い切る大きさの画像の拒否
 * - JPEG に記録された撮影方向の読み取り
 */
package dev.ruvo.shell;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ColorSpace;
import android.media.ExifInterface;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.ByteBuffer;

/** 画像を画素の配列に直す。 */
final class ImageReader {
	/** 読む画素の数の上限。1画素に4バイト使うので、約130 MB に当たる。 */
	private static final long MAX_PIXELS = 1L << 25;
	/**
	 * 展開した画像の、長い辺の上限。カメラの写真をそのまま展開すると1枚で約48MBになり、
	 * 数枚でアプリが終了させられるので、縮めて展開する。配置には縮める前の大きさを使う。
	 */
	private static final int MAX_SIDE = 2048;

	/** 1画素のバイト数。 */
	private static final int PIXEL = 4;

	/** 作らせない。 */
	private ImageReader() {}

	/** 画像を読み、展開した大きさ、撮影方向、縮める前の大きさを size に書く。読めないか、大きすぎれば null。 */
	static byte[] read(byte[] data, int[] size) {
		BitmapFactory.Options options = new BitmapFactory.Options();

		options.inJustDecodeBounds = true;
		BitmapFactory.decodeByteArray(data, 0, data.length, options);
		long pixels = (long) options.outWidth * options.outHeight;

		if (options.outWidth <= 0 || options.outHeight <= 0 || pixels > MAX_PIXELS) {
			return null;
		}

		boolean jpeg = "image/jpeg".equals(options.outMimeType);
		int naturalWidth = options.outWidth;
		int naturalHeight = options.outHeight;
		int sample = 1;

		// 長い辺が上限に収まるまで、半分ずつに縮めて展開する。
		while (Math.max(naturalWidth, naturalHeight) / sample > MAX_SIDE) {
			sample *= 2;
		}

		options.inSampleSize = sample;
		options.inJustDecodeBounds = false;
		options.inScaled = false;
		// この形式のメモリの並びは、名前と違って RGBA で、アルファは乗算済みになる。
		options.inPreferredConfig = Bitmap.Config.ARGB_8888;
		options.inPreferredColorSpace = ColorSpace.get(ColorSpace.Named.SRGB);
		Bitmap bitmap = BitmapFactory.decodeByteArray(data, 0, data.length, options);

		if (bitmap == null) {
			return null;
		}

		try {
			int width = bitmap.getWidth();
			int height = bitmap.getHeight();

			if (bitmap.getConfig() != Bitmap.Config.ARGB_8888
					|| bitmap.getRowBytes() != width * PIXEL) {
				return null;
			}

			size[0] = width;
			size[1] = height;
			size[2] = jpeg ? orientation(data) : 0;
			size[3] = naturalWidth;
			size[4] = naturalHeight;
			byte[] result = new byte[width * height * PIXEL];

			bitmap.copyPixelsToBuffer(ByteBuffer.wrap(result));
			return result;
		} finally {
			bitmap.recycle();
		}
	}

	/** JPEG の撮影方向を返す。記録がないか壊れていれば 0。BitmapFactory は向きを直さない。 */
	private static int orientation(byte[] data) {
		try {
			return new ExifInterface(new ByteArrayInputStream(data))
					.getAttributeInt(ExifInterface.TAG_ORIENTATION, 0);
		} catch (IOException | RuntimeException invalid) {
			return 0;
		}
	}
}
