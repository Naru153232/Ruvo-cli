/** クリップボードに置いた画像一件だけを、OS が許可した相手に読ませる。 */
package dev.ruvo.shell;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import java.io.File;
import java.io.FileNotFoundException;

/** 公開せず、貼り付け先への一時的な読み取り許可だけを使う。 */
public final class ClipImageProvider extends ContentProvider {
	/** 画像を置く固定の場所。 */
	static File file(Context context) {
		return new File(context.getCacheDir(), "ruvo-clipboard.png");
	}

	/** 準備は要らない。 */
	@Override
	public boolean onCreate() {
		return true;
	}

	/** 固定の一件を読み取りだけで開く。依頼されたパスは使わない。 */
	@Override
	public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
		if (!"r".equals(mode)) {
			throw new FileNotFoundException();
		}

		return ParcelFileDescriptor.open(file(getContext()), ParcelFileDescriptor.MODE_READ_ONLY);
	}

	/** 常に PNG。 */
	@Override
	public String getType(Uri uri) {
		return "image/png";
	}

	/** 一覧は提供しない。 */
	@Override
	public Cursor query(Uri uri, String[] columns, String where, String[] values, String order) {
		return null;
	}

	/** 追加は受け付けない。 */
	@Override
	public Uri insert(Uri uri, ContentValues values) {
		return null;
	}

	/** 削除は受け付けない。 */
	@Override
	public int delete(Uri uri, String where, String[] values) {
		return 0;
	}

	/** 変更は受け付けない。 */
	@Override
	public int update(Uri uri, ContentValues content, String where, String[] values) {
		return 0;
	}
}
